// SPDX-License-Identifier: MIT OR Apache-2.0

//! The trust policy and resource limits ADR-0009 promised.
//!
//! `docs/ARCHITECTURE.md` §11 states the central security fact this module answers to: a `.ly`
//! file is not data, it is a program with the full authority of the user who compiles it. Building
//! is therefore a privileged action, and this module is where that becomes code rather than a
//! sentence in a design document. `docs/SECURITY-BUILD.md` is the narrative counterpart of this
//! module: what is actually enforced, on which platform, and — just as importantly — what is not.
//!
//! # What this module is not
//!
//! It is not a sandbox. [`ResourceLimits`] and [`isolated_working_dir`] are defence in depth
//! against an accidental or lazy bad actor — a music function that writes a stray file next to the
//! score it is compiling, a `\repeat unfold` that never ends. The real boundary against a
//! determined attacker is
//! [ADR-0009](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0009-out-of-process-lilypond.md)'s
//! decision to run LilyPond out of process at all, which this crate has always honoured.

use std::time::Duration;

use lilycore::vfs::VfsPath;
use lilyproject::model::Project;

use crate::cache::BuildCacheKey;
use crate::error::Result;
use crate::process::DEFAULT_TIMEOUT;
use crate::request::BuildRequest;

// Re-exported so that a caller needing only `lilybuild` can name the level this module gates on.
// The type and the record of it live in `lilyproject::trust`, outside every project directory.
pub use lilyproject::trust::TrustLevel;

/// Confirms whether an [`TrustLevel::Untrusted`] project may be built.
///
/// A trait rather than a callback stored anywhere (contract AC-3's spirit applied to a decision
/// rather than a cancellation): `lilybuild` never renders a dialog itself — that is GUI territory —
/// but it refuses to proceed without an affirmative answer from whichever caller supplies one.
/// `apps/lilyforge-cli` implements this with its `--trust` flag; the IDE implements it with an
/// actual dialog.
pub trait TrustConfirmation: std::fmt::Debug + Send + Sync {
    /// `true` to proceed with the build, `false` to refuse it.
    fn confirm(&self, project: &Project) -> bool;
}

/// A confirmation hook that always answers `true`.
///
/// For a caller that has already gated trust upstream of `lilybuild` (the CLI's `--trust` flag
/// resolves to this once the flag is present) and for tests that are not exercising trust itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct AlwaysConfirm;

impl TrustConfirmation for AlwaysConfirm {
    fn confirm(&self, _project: &Project) -> bool {
        true
    }
}

/// A confirmation hook that always answers `false`. The CLI's non-interactive default: absent
/// `--trust`, an `Untrusted` project is always refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct NeverConfirm;

impl TrustConfirmation for NeverConfirm {
    fn confirm(&self, _project: &Project) -> bool {
        false
    }
}

/// The trust policy's permission to run LilyPond on one [`BuildRequest`].
///
/// [`crate::process::Builder::run`] refuses a request that carries none, so the policy holds on
/// every path that ends in a LilyPond process, not only on those that remembered to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approval(());

impl Approval {
    /// Permission for a project at `trust`: none unless it is trusted.
    #[must_use]
    pub const fn for_level(trust: TrustLevel) -> Option<Self> {
        match trust {
            TrustLevel::Trusted => Some(Self(())),
            TrustLevel::Untrusted => None,
        }
    }

    /// Permission for source LilyForge wrote itself, such as a project it has just generated and
    /// is compiling before the user keeps it.
    #[must_use]
    pub const fn for_generated_source() -> Self {
        Self(())
    }
}

/// The result of applying the trust policy to one build request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustDecision {
    /// The build may proceed: the project is [`TrustLevel::Trusted`], or confirmation was given.
    Proceed,
    /// The build must not run. **Not an error** (per this crate's error-handling policy) — a
    /// build that did not happen because the user said no is a normal, reportable outcome.
    Refused,
}

impl TrustDecision {
    /// `true` for [`TrustDecision::Proceed`].
    #[must_use]
    pub const fn is_proceed(self) -> bool {
        matches!(self, Self::Proceed)
    }
}

/// Decide whether a build of `project` may proceed, given its recorded trust level.
///
/// A [`TrustLevel::Trusted`] project never consults `confirmation` at all — confirmation is asked
/// at least once per project, and a caller records the answer in
/// `lilyproject::trust::TrustStore` rather than this module tracking anything of its own.
/// `lilybuild` holds no state across calls.
#[must_use]
pub fn gate(
    trust: TrustLevel,
    project: &Project,
    confirmation: &dyn TrustConfirmation,
) -> TrustDecision {
    match trust {
        TrustLevel::Trusted => TrustDecision::Proceed,
        TrustLevel::Untrusted => {
            if confirmation.confirm(project) {
                TrustDecision::Proceed
            } else {
                TrustDecision::Refused
            }
        }
    }
}

/// Resource limits applied to the LilyPond child process.
///
/// # What is actually enforced, and on what platform
///
/// - **`timeout`** is real and enforced on every platform: it is
///   [`crate::process::Builder::run`]'s own `req.timeout`. It is **not a security boundary on its
///   own** — restated here, beside the field a reader might otherwise mistake for one: a hung
///   process that is killed after ten minutes has still had ten minutes to do damage within
///   whatever else confines it.
/// - **Working-directory confinement** is real and enforced on every platform: see
///   [`isolated_working_dir`]. It is applied by setting [`BuildRequest::working_dir`], which
///   [`crate::process::Builder::run`] already uses unconditionally as the child's `cwd`.
/// - **`memory_ceiling`** is **aspirational**. This crate is `#![forbid(unsafe_code)]`
///   (`docs/CONVENTIONS.md` §1.1), and applying an OS memory limit to a child process — `setrlimit`
///   between `fork` and `exec` on Unix, a Job Object on Windows — needs either `unsafe` in this
///   crate or a dependency nothing yet justifies (`docs/DEPENDENCIES.md` requires a justification
///   per crate, and "let this one field do something" is not one). Stated plainly here, because
///   implying uniform protection that does not exist is worse than naming the gap. A future need
///   for a real ceiling has a clean, additive path: a safe wrapper crate evaluated and recorded in
///   `docs/DEPENDENCIES.md`, consumed from `crate::process` alongside the timeout it already has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceLimits {
    /// The wall-clock timeout. See the type's own documentation for why this is not a security
    /// boundary by itself.
    pub timeout: Duration,
    /// A memory ceiling in bytes, if one is wanted. **Not enforced today**; see the type's own
    /// documentation.
    pub memory_ceiling: Option<u64>,
}

impl Default for ResourceLimits {
    /// [`crate::process::DEFAULT_TIMEOUT`] and no memory ceiling.
    fn default() -> Self {
        Self {
            timeout: DEFAULT_TIMEOUT,
            memory_ceiling: None,
        }
    }
}

/// The isolated working directory a build under the trust policy runs in, never the project root.
///
/// One directory per cache key, under `<cache_dir>/work/<key>`, so that a failed build's auxiliary
/// files are inspectable at a stable, predictable location rather than a directory that is thrown
/// away the moment the process exits. It is not cleaned up by this function;
/// [`crate::cache::ArtifactStore::gc`] reclaims it the same way it reclaims artifact entries, since
/// both live under the same cache root.
///
/// Only the entry point's own directory and the request's `-I` include paths are reachable through
/// the argument vector LilyPond is actually given — this function creates the directory but does
/// not by itself change what the command line makes visible; that is
/// [`crate::cmdline::CommandLine::build`]'s existing behaviour of writing absolute, resolved paths.
///
/// # Errors
///
/// [`crate::error::BuildError::Io`] if the directory cannot be created.
pub fn isolated_working_dir(cache_dir: &VfsPath, key: &BuildCacheKey) -> Result<VfsPath> {
    let dir = cache_dir
        .join("work")
        .and_then(|dir| dir.join(key.as_str()))
        .map_err(crate::error::BuildError::Core)?;
    std::fs::create_dir_all(dir.as_std_path()).map_err(crate::error::BuildError::Io)?;
    Ok(dir)
}

/// Apply [`ResourceLimits`] and [`isolated_working_dir`] to `req`, returning the confined request.
///
/// Sets `working_dir` to the isolated directory and `timeout` to `limits.timeout`; every other
/// field, including `output_dir`, is unchanged — artifacts still land where the caller asked for
/// them, only the child's own current directory moves.
///
/// # Errors
///
/// As [`isolated_working_dir`].
pub fn confine(
    mut req: BuildRequest,
    limits: &ResourceLimits,
    cache_dir: &VfsPath,
    key: &BuildCacheKey,
) -> Result<BuildRequest> {
    req.working_dir = isolated_working_dir(cache_dir, key)?;
    req.timeout = Some(limits.timeout);
    Ok(req)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs};
    use lilyproject::model::OpenOptions;

    use super::*;

    fn project(dir: &std::path::Path) -> Project {
        let mut vfs = Vfs::new(
            std::sync::Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let root = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();
        let (project, _diagnostics) = Project::open(
            &root,
            &mut vfs,
            &OpenOptions::default(),
            &CancellationToken::new(),
        )
        .unwrap();
        project
    }

    #[test]
    fn a_trusted_project_never_asks_for_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let decision = gate(TrustLevel::Trusted, &project(dir.path()), &NeverConfirm);
        assert_eq!(decision, TrustDecision::Proceed);
    }

    #[test]
    fn an_untrusted_project_is_refused_without_confirmation() {
        let dir = tempfile::tempdir().unwrap();
        let decision = gate(TrustLevel::Untrusted, &project(dir.path()), &NeverConfirm);
        assert_eq!(decision, TrustDecision::Refused);
    }

    #[test]
    fn an_untrusted_project_proceeds_when_confirmed() {
        let dir = tempfile::tempdir().unwrap();
        let decision = gate(TrustLevel::Untrusted, &project(dir.path()), &AlwaysConfirm);
        assert_eq!(decision, TrustDecision::Proceed);
    }

    #[test]
    fn the_isolated_working_directory_is_created_and_stable_across_calls() {
        let cache = tempfile::tempdir().unwrap();
        let cache_dir = VfsPath::new(camino::Utf8Path::from_path(cache.path()).unwrap()).unwrap();
        let key = crate::cache::tests_support::key("abc123");

        let first = isolated_working_dir(&cache_dir, &key).unwrap();
        assert!(first.as_std_path().is_dir());
        let second = isolated_working_dir(&cache_dir, &key).unwrap();
        assert_eq!(first, second);
    }
}
