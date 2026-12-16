// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`eval`] — evaluation in a **dedicated** LilyPond process, spawned fresh through
//! `lilybuild::process::Builder` for this one request, never the user's own artifact-producing
//! build. See `docs/SCHEME-DEBUGGER.md` for the security framing this module is written against —
//! the same one `docs/SECURITY-BUILD.md` already established for ordinary builds: process isolation
//! is real, everything else is a documented, named limit, never claimed as a sandbox.
//!
//! # Why this takes a caller-built [`BuildRequest`] skeleton
//!
//! `grobtrace` depends on `lilyproject` only as a dev-dependency (see `Cargo.toml`'s own
//! comment) — constructing a [`BuildRequest`] from scratch needs `lilyproject::include::CompilationUnit`,
//! which this crate's production code must not depend on. `crate::trace::collect::prepare`
//! already established the pattern this module follows: the caller supplies an already-built
//! request naming a scratch entry file and working/output directories (typically isolated via
//! `lilybuild::trust::isolated_working_dir`/`confine`, exactly as every other build entry point
//! already does — this module does not call those itself, since the trust *decision* is already
//! carried on [`SchemeRequest::trust`]), and this module writes the evaluation wrapper's content
//! into that entry file rather than choosing its own path.

use std::time::{Duration, Instant};

use lilybuild::outcome::{BuildOutcome, BuildStatus};
use lilybuild::process::{Builder, Stream};
use lilybuild::request::BuildRequest;
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::Diagnostic;

use crate::analysis::AnalysisCompleteness;

use super::request::SchemeRequest;
use super::value::{self, SchemeValue, ValueParseError, GUILE_PRINTER};

/// The name of the file [`eval`] writes the tagged result to, inside the request's own working
/// directory.
const RESULT_FILE_NAME: &str = "_lilyforge_eval_result.sexpr";

/// The full result of one dedicated evaluation.
#[derive(Debug)]
pub struct SchemeResult {
    /// The evaluated value, when evaluation reached a result at all.
    pub value: Option<SchemeValue>,
    /// Standard output the LilyPond process produced.
    pub stdout: String,
    /// Standard error the LilyPond process produced.
    pub stderr: String,
    /// Diagnostics `lilybuild` parsed from the process's output.
    pub diagnostics: Vec<Diagnostic>,
    /// How long the process ran.
    pub duration: Duration,
    /// Whether a value was actually obtained, and if not, why.
    pub completeness: AnalysisCompleteness,
}

/// Why [`eval`] could not even attempt evaluation.
#[derive(Debug, thiserror::Error)]
pub enum SchemeError {
    /// [`SchemeRequest::trust`] was not
    /// [`lilybuild::trust::TrustDecision::Proceed`]: the trust policy is enforced before anything
    /// is spawned.
    #[error("evaluation refused: the trust policy did not approve this request")]
    TrustRefused,
    /// `base` (the caller-supplied request skeleton) has no resolvable entry file to write the
    /// wrapper into.
    #[error("the build request has no resolvable entry point")]
    NoEntry,
    /// The wrapper `.ly` file could not be written.
    #[error("cannot write the evaluation wrapper to {path}: {detail}")]
    WrapperWrite {
        /// Where the write was attempted.
        path: String,
        /// What went wrong.
        detail: String,
    },
    /// Spawning or running the dedicated process itself failed (not a LilyPond-side failure,
    /// which is data on [`SchemeResult`] instead — see `docs/CONVENTIONS.md`'s EH-4).
    #[error(transparent)]
    Build(#[from] lilybuild::error::BuildError),
}

/// Build the wrapper `.ly` source: a `\version` line for `version`, the bounded printer, and the
/// user's `expression` spliced literally as Scheme source inside a `(begin ...)` — never quoted
/// data passed through a second `eval`, so ordinary LilyPond error reporting (line/column) still
/// applies to a syntactically broken expression.
/// `version` is generic over `Display` rather than named as `lilytool::LilyPondVersion` directly:
/// this crate's dependency charter (`docs/ARCHITECTURE.md` §3.9) permits only `lilycore`,
/// `lilybuild`, `lilyparse`, `groblens` — `lilytool::Toolchain::version` (reached through
/// `base.toolchain`, a `lilybuild` type) is used by [`eval`] without this module needing its own
/// dependency on `lilytool` to name the type.
fn wrapper_source(
    request: &SchemeRequest,
    version: impl std::fmt::Display,
    result_path: &str,
) -> String {
    let entry_include = request
        .context
        .entry
        .as_ref()
        .map(|path| format!("\\include \"{path}\"\n"))
        .unwrap_or_default();

    format!(
        r#"\version "{version}"
{entry_include}
#(begin
{printer}

(call-with-current-continuation
  (lambda (k)
    (with-exception-handler
      (lambda (exn)
        (k (lilyforge-write-tagged
             (cons 'error (lilyforge-bounded-string (format #f "~a" exn)))
             "{result_path}")))
      (lambda ()
        (let ((lilyforge-eval-result (begin {expression})))
          (lilyforge-write-tagged (lilyforge-tag-value lilyforge-eval-result 0) "{result_path}")))
      #:unwind? #t)))
)
"#,
        printer = GUILE_PRINTER,
        expression = request.expression,
    )
}

fn stream_text(outcome: &BuildOutcome, stream: Stream) -> String {
    outcome
        .log
        .lines()
        .filter(|line| line.stream == stream)
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Evaluate `request.expression` in a fresh, dedicated LilyPond process.
///
/// `base` is a caller-built [`BuildRequest`] skeleton — see the module documentation for why this
/// crate cannot construct one itself. Its entry file is overwritten with the evaluation wrapper;
/// every other field (`working_dir`, `output_dir`, `include_paths`) is used exactly as the caller
/// set it. `base.timeout` is overridden with `request.limits.timeout`.
///
/// # Errors
///
/// [`SchemeError`] when evaluation could not even be attempted (trust refusal, no entry, wrapper
/// write failure, process spawn failure). A LilyPond-side failure, timeout, or cancellation is
/// **not** an error — it is a [`SchemeResult`] with `value: None` and an explanatory
/// [`AnalysisCompleteness`], per this crate's own EH-4 convention.
pub async fn eval(
    request: &SchemeRequest,
    mut base: BuildRequest,
    builder: &Builder,
    token: &CancellationToken,
) -> Result<SchemeResult, SchemeError> {
    if !request.trust.is_proceed() {
        return Err(SchemeError::TrustRefused);
    }

    let entry_path = base.entry_path().cloned().ok_or(SchemeError::NoEntry)?;
    let result_path =
        base.working_dir
            .join(RESULT_FILE_NAME)
            .map_err(|err| SchemeError::WrapperWrite {
                path: base.working_dir.to_string(),
                detail: err.to_string(),
            })?;

    let source = wrapper_source(
        request,
        base.toolchain.version(),
        result_path.as_std_path().to_string_lossy().as_ref(),
    );
    std::fs::write(entry_path.as_std_path(), source).map_err(|err| SchemeError::WrapperWrite {
        path: entry_path.to_string(),
        detail: err.to_string(),
    })?;

    base.timeout = Some(request.limits.timeout);

    let started = Instant::now();
    let outcome = builder.run(&base, token).await?;
    let duration = started.elapsed();

    let stdout = stream_text(&outcome, Stream::Stdout);
    let stderr = stream_text(&outcome, Stream::Stderr);

    let (value, completeness) = match &outcome.status {
        BuildStatus::TimedOut => (
            None,
            AnalysisCompleteness::Unavailable("timeout".to_owned()),
        ),
        BuildStatus::Cancelled => (
            None,
            AnalysisCompleteness::Unavailable("cancelled".to_owned()),
        ),
        BuildStatus::NotRun { reason } => (None, AnalysisCompleteness::Unavailable(reason.clone())),
        BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings | BuildStatus::Failed => {
            match std::fs::read_to_string(result_path.as_std_path()) {
                Ok(text) => match value::parse_result(&text) {
                    Ok(value) => (Some(value), AnalysisCompleteness::Complete),
                    Err(ValueParseError::Malformed(_) | ValueParseError::UnknownShape(_)) => (
                        None,
                        AnalysisCompleteness::Unavailable(
                            "the evaluation result could not be parsed".to_owned(),
                        ),
                    ),
                },
                Err(_) => (
                    None,
                    AnalysisCompleteness::Unavailable(
                        "no result was written (the process likely failed before evaluating)"
                            .to_owned(),
                    ),
                ),
            }
        }
    };

    Ok(SchemeResult {
        value,
        stdout,
        stderr,
        diagnostics: outcome.diagnostics,
        duration,
        completeness,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_wrapper_splices_the_expression_and_result_path_literally() {
        let request = SchemeRequest::new("(+ 1 2)", lilybuild::trust::TrustDecision::Proceed);
        let version = lilytool::LilyPondVersion::new(2, 26, 0);
        let source = wrapper_source(&request, version, "/tmp/result.sexpr");
        assert!(source.contains("(+ 1 2)"));
        assert!(source.contains("/tmp/result.sexpr"));
        assert!(source.contains("lilyforge-tag-value"));
        assert!(source.contains("2.26.0"));
    }

    #[test]
    fn a_bare_context_writes_no_include_line() {
        let request = SchemeRequest::new("#t", lilybuild::trust::TrustDecision::Proceed);
        let version = lilytool::LilyPondVersion::new(2, 26, 0);
        let source = wrapper_source(&request, version, "/tmp/result.sexpr");
        assert!(!source.contains("\\include"));
    }
}
