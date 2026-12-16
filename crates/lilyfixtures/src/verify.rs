// SPDX-License-Identifier: MIT OR Apache-2.0

//! Checking the corpus's declared expectations against a real LilyPond.
//!
//! Every fixture's stated expectation is verified against the real LilyPond, and this module is the
//! engine behind both `lilyforge fixtures verify` and the gated test in `tests/corpus.rs`.
//!
//! # Why this compiles rather than probes
//!
//! [`lilytool::exec`] exists to ask a binary questions and is documented as never becoming a
//! process manager. Compiling a score is not asking a question. So this module runs LilyPond itself
//! — spawn, poll with a deadline, kill and reap if the deadline passes, otherwise capture — and
//! that is **also** not the process manager: that is `lilybuild`'s, with streaming output,
//! process-tree termination and a trust policy. This crate sits below `lilybuild` in the dependency
//! graph, so it keeps this one minimal loop of its own rather than calling it.
//!
//! # Every invocation has a deadline
//!
//! `compile` runs every LilyPond invocation under `run::timeout()`, killing and reaping the
//! child if it is exceeded and reporting [`ExpectationKind::FailsToCompile`] with a `detail` that
//! says so explicitly — never one of LilyPond's own diagnostic lines it did not actually produce.
//! This follows the same spawn-poll-kill shape
//! [`lilytool::exec::run`](../../lilytool/src/exec.rs) uses for probes, reimplemented locally
//! rather than reused: that function is `pub(crate)` to `lilytool` and its own module
//! documentation draws a deliberate boundary around what it is for (a few kilobytes, well under a
//! second) that a fixture-compiling timeout an order of magnitude longer does not fit.
//!
//! `run::DEFAULT_TIMEOUT` is a general backstop against any fixture that turns out to be slow —
//! sized with real margin above the slowest *legitimate* fixture measured, `large/multi-movement`
//! at roughly fifteen seconds (its page-per-movement layout costs far more than its line count of
//! 467 suggests; `large/long-file`'s 5 454 lines, by contrast, compile in about three seconds — line
//! count alone does not predict engraving cost). It is **not** the primary defence against
//! `fixtures/includes/cycle-a.ly`, whose `\include` chain resolves to a file including itself and
//! which real GNU LilyPond 2.26.0 does not detect and stop — it recurses, measured empirically at
//! roughly 1 GiB of resident memory growth *per second*, with no sign of ever stopping on its own,
//! while every legitimate fixture in the corpus (including the slow ones above) peaks under
//! 250 MiB. A wall-clock bound wide enough for a genuinely slow-but-finite compile is, at that
//! growth rate, nowhere near tight enough to keep a fixture shaped like that safe — tens of
//! gigabytes either way. So `fixtures/includes/cycle-a.ly` is **excluded from the automatic,
//! gated corpus sweep** in `tests/corpus.rs` instead of relied upon to hit this timeout safely;
//! see that test's own comment. `compile` and its timeout still apply if a caller
//! selects it explicitly (`lilyforge fixtures verify --id includes/cycle-a`, for instance), as a
//! last-resort bound rather than a tight one.
//!
//! # The locale, and a finding that matters
//!
//! Verification runs LilyPond with **`LC_ALL=C.UTF-8`**, not `LC_ALL=C`.
//!
//! Verified on macOS 14.8 with LilyPond 2.26.0: under `LC_ALL=C`, LilyPond **cannot open an input
//! file whose name contains a non-ASCII character**. `fixtures/unicode/sinfonía-española.ly`
//! compiles under the user's locale and under `C.UTF-8`, and fails under `C` with
//! `fatal error: failed files: "sinfon??a-espa??ola.ly"`.
//!
//! `C.UTF-8` keeps the diagnostics in English — which is what makes the warning scan below reliable
//! — while leaving the filesystem encoding UTF-8. **`lilybuild` uses `C.UTF-8` rather than `C` for
//! the same reason**, and `docs/TOOLCHAIN.md` records it. `lilytool`'s probe helper keeps plain `C`
//! and is correct to: a probe passes no file names at all.

use std::process::Command;

use camino::Utf8PathBuf;
use lilytool::Toolchain;

use crate::corpus::{Expectation, ExpectationKind, Fixture};
use crate::error::{FixtureError, Result};
use crate::harness::materialise;
use crate::run::{self, Finished};

/// The log level verification asks for.
///
/// Not `--silent`, which is `--loglevel=ERROR` and hides every warning — under which
/// [`Expectation::CompilesWithWarnings`] would be indistinguishable from
/// [`Expectation::Compiles`], and half the corpus's claims would be unverifiable.
const LOG_LEVEL: &str = "--loglevel=WARN";

/// What a fixture actually did, next to what it was supposed to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verification {
    /// The fixture.
    pub id: String,
    /// What the manifest claims.
    pub declared: Expectation,
    /// What LilyPond did.
    pub observed: ExpectationKind,
    /// LilyPond's own first complaint, when it had one. Prose, for a report; nothing matches on it.
    pub detail: Option<String>,
}

impl Verification {
    /// Whether the claim held.
    #[must_use]
    pub fn agrees(&self) -> bool {
        self.declared.kind() == self.observed
    }
}

/// A whole verification run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VerificationReport {
    /// One entry per fixture verified, in selection order.
    pub verifications: Vec<Verification>,
}

impl VerificationReport {
    /// The fixtures whose declared expectation did not hold.
    #[must_use]
    pub fn disagreements(&self) -> Vec<&Verification> {
        self.verifications
            .iter()
            .filter(|verification| !verification.agrees())
            .collect()
    }

    /// How many agreed.
    #[must_use]
    pub fn agreements(&self) -> usize {
        self.verifications
            .iter()
            .filter(|verification| verification.agrees())
            .count()
    }

    /// Whether every declared expectation held.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.disagreements().is_empty()
    }
}

/// Compile every fixture in `fixtures` with `toolchain` and compare the outcome to its claim.
///
/// Materialises the selection into a temporary tree first, so that nothing is written into the
/// corpus and two runs cannot collide. The tree is removed when this function returns.
///
/// **Blocks**, for as long as compiling the selection takes — seconds for the small categories,
/// longer for `large` (contract AC-5) — bounded above by `fixtures.len() * run::timeout()`, since
/// each fixture's own compile is individually deadlined; see the module documentation's *Every
/// invocation has a deadline* section.
///
/// # Errors
///
/// [`FixtureError::Materialise`] if the temporary tree cannot be built, and
/// [`FixtureError::Compile`] if LilyPond cannot be executed at all. A fixture that LilyPond rejects
/// is **not** an error: it is an observation, and it is what this function is for.
pub fn verify(toolchain: &Toolchain, fixtures: &[&Fixture]) -> Result<VerificationReport> {
    let tree = materialise(fixtures)?;
    let output_root = tree.root().join("output");
    std::fs::create_dir_all(&output_root).map_err(|source| FixtureError::Materialise { source })?;

    let mut report = VerificationReport::default();
    for fixture in fixtures {
        let meta = fixture.metadata();
        let Some(source) = tree.path_of(&meta.id) else {
            continue;
        };

        // A per-fixture output stem, so that two fixtures with the same file name in different
        // categories cannot overwrite each other's output.
        let stem = output_root.join(meta.id.replace('/', "__"));
        let observed = compile(toolchain, source, &stem, fixture, tree.root())?;

        report.verifications.push(Verification {
            id: meta.id.clone(),
            declared: meta.expectation.clone(),
            observed: observed.kind,
            detail: observed.detail,
        });
    }

    Ok(report)
}

/// What one compilation produced.
struct Observed {
    kind: ExpectationKind,
    detail: Option<String>,
}

fn compile(
    toolchain: &Toolchain,
    source: &camino::Utf8Path,
    output_stem: &camino::Utf8Path,
    fixture: &Fixture,
    tree_root: &camino::Utf8Path,
) -> Result<Observed> {
    let binary = toolchain.binary();
    let mut command = Command::new(binary.as_std_path());
    command
        .arg(LOG_LEVEL)
        // SVG rather than the default PDF: no Ghostscript, so it is faster and has fewer ways to
        // fail for reasons that are not the fixture's. `--svg` rather than `-dbackend=svg`, which
        // sets the backend and leaves the *format* at its PDF default — and then warns on every
        // single compilation that it is "ignoring unsupported formats (pdf)". That warning is not
        // the fixture's, and under `-dbackend=svg` it would make every fixture in the corpus look
        // like it compiles with warnings.
        .arg("--svg")
        .arg("-o")
        .arg(output_stem.as_std_path());

    // The corpus's own include directories, remapped into the temporary tree.
    for directory in &fixture.metadata().include_path {
        command
            .arg("-I")
            .arg(tree_root.join(directory).as_std_path());
    }

    command
        .arg(source.as_std_path())
        .current_dir(tree_root.as_std_path())
        // See the module documentation: `C.UTF-8`, never plain `C`.
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
        .env("LANGUAGE", "");

    // Resolved once, so the bound that fires and the bound the report names cannot disagree.
    let timeout = run::timeout();
    // A fixture declared not to compile may be one LilyPond never finishes, so its deadline is an
    // answer. One declared to compile is not expected to reach it.
    let repeat_timeouts = fixture.metadata().expectation.kind() != ExpectationKind::FailsToCompile;
    let outcome =
        run::until_it_answers(&mut command, timeout, repeat_timeouts).map_err(|source| {
            FixtureError::Compile {
                id: fixture.id().to_owned(),
                binary: Utf8PathBuf::from(binary.as_str()),
                source,
            }
        })?;

    let Finished::Exited(output) = outcome else {
        // See the module documentation's *Every invocation has a deadline* section: this is a
        // safety bound firing, not a diagnosis, so `detail` says exactly that rather than
        // fabricating or omitting one.
        tracing::warn!(
            id = fixture.id(),
            timeout_s = timeout.as_secs(),
            "verification compile exceeded its timeout and was killed"
        );
        return Ok(Observed {
            kind: ExpectationKind::FailsToCompile,
            detail: Some(format!(
                "LilyForge's own verification timeout ({}s) elapsed before LilyPond finished, and \
                 the process was killed — not one of LilyPond's own diagnostics",
                timeout.as_secs()
            )),
        });
    };
    let success = output.status.success();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let combined = format!("{stderr}{stdout}");

    let kind = if success {
        if combined.lines().any(is_warning) {
            ExpectationKind::CompilesWithWarnings
        } else {
            ExpectationKind::Compiles
        }
    } else {
        ExpectationKind::FailsToCompile
    };

    let detail = combined
        .lines()
        .find(|line| is_warning(line) || is_error(line))
        .map(|line| line.trim().to_owned());

    Ok(Observed { kind, detail })
}

/// Whether a LilyPond output line is a warning.
///
/// Matches the `warning:` and `programming error:` labels LilyPond emits under a C locale. The
/// scan is on the label rather than on the whole line so that a *score* containing the word
/// "warning" in a `\markup` cannot be mistaken for one — which the corpus does not currently do and
/// which a corpus of user-supplied files certainly would.
fn is_warning(line: &str) -> bool {
    line.contains("warning:") || line.contains("programming error:")
}

fn is_error(line: &str) -> bool {
    line.contains("error:")
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn verification(declared: Expectation, observed: ExpectationKind) -> Verification {
        Verification {
            id: "a/b".to_owned(),
            declared,
            observed,
            detail: None,
        }
    }

    #[test]
    fn a_verification_agrees_when_the_kinds_match_whatever_the_reason_says() {
        assert!(verification(
            Expectation::FailsToCompile {
                reason: "unbalanced braces".to_owned()
            },
            ExpectationKind::FailsToCompile
        )
        .agrees());
        assert!(!verification(Expectation::Compiles, ExpectationKind::FailsToCompile).agrees());
        assert!(
            !verification(Expectation::Compiles, ExpectationKind::CompilesWithWarnings).agrees()
        );
    }

    #[test]
    fn a_report_separates_agreements_from_disagreements() {
        let report = VerificationReport {
            verifications: vec![
                verification(Expectation::Compiles, ExpectationKind::Compiles),
                verification(Expectation::Compiles, ExpectationKind::FailsToCompile),
                verification(
                    Expectation::CompilesWithWarnings,
                    ExpectationKind::CompilesWithWarnings,
                ),
            ],
        };
        assert_eq!(report.agreements(), 2);
        assert_eq!(report.disagreements().len(), 1);
        assert!(!report.is_clean());
    }

    #[test]
    fn an_empty_report_is_clean() {
        assert!(VerificationReport::default().is_clean());
    }

    #[test]
    fn warning_and_error_labels_are_recognised_and_prose_is_not() {
        assert!(is_warning("c.ly:2:8: warning: bar check failed at: 1/2"));
        assert!(is_warning("programming error: this should not happen"));
        assert!(is_error("c.ly:2:6: error: unknown command"));
        // A score that merely mentions the word.
        assert!(!is_warning(
            "{ c4^\\markup { \"a warning to the reader\" } }"
        ));
        assert!(!is_error("{ c4^\\markup { \"errors are human\" } }"));
    }
}
