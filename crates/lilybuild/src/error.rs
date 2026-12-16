// SPDX-License-Identifier: MIT OR Apache-2.0

//! What can go wrong while building, and what makes a profile or a request invalid.
//!
//! Per EH-4 (`docs/CONVENTIONS.md` §3): **a failing LilyPond invocation is not an error.** A score
//! with a syntax error is a [`crate::outcome::BuildOutcome`] with `status: Failed`, not a
//! [`BuildError`]. This module is reserved for the smaller set of things that mean LilyForge itself
//! could not attempt the build at all.

use std::time::Duration;

use lilycore::error::CoreError;
use lilycore::vfs::VfsPath;
use lilytool::{Backend, LilyPondVersion};

/// The result of a `lilybuild` operation.
pub type Result<T> = std::result::Result<T, BuildError>;

/// Everything that can go wrong inside `lilybuild`, short of a compilation that merely produced
/// diagnostics.
#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    /// The request carries no [`crate::trust::Approval`]: its project is not trusted.
    #[error("this project is not trusted, so LilyPond was not run on it")]
    Untrusted,

    /// The toolchain named in the request cannot be used: it no longer exists at its recorded
    /// path, or is not executable.
    #[error("the toolchain at {path} is not usable: {reason}")]
    ToolchainUnusable {
        /// The binary that was to be used.
        path: VfsPath,
        /// Why not.
        reason: String,
    },

    /// The command line failed validation against the toolchain's capabilities. Carries every
    /// problem found: a user with three bad options should learn all three at once.
    #[error("the build profile is invalid: {} problem(s)", .0.len())]
    Validation(Vec<ValidationError>),

    /// The child process could not be started at all.
    #[error("cannot execute {binary}")]
    Spawn {
        /// The LilyPond binary.
        binary: VfsPath,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// The output directory does not exist and could not be created, or exists and is not
    /// writable.
    #[error("the output directory {path} is not writable")]
    OutputDirUnwritable {
        /// The directory LilyForge tried to use.
        path: VfsPath,
        /// The underlying I/O failure.
        #[source]
        source: std::io::Error,
    },

    /// The build ran longer than its configured timeout and was killed.
    ///
    /// This is distinct from [`crate::outcome::BuildStatus::TimedOut`]: that is the *outcome* of a
    /// build that started; this variant is for a timeout that fired before the child could even be
    /// reaped after a cancellation race. In the ordinary case a timeout is reported as an outcome,
    /// never as this error — see [`crate::process`].
    #[error("the build did not finish within {}ms and was terminated", .0.as_millis())]
    TimedOut(Duration),

    /// The build was cancelled before it produced any outcome to report.
    #[error("the build was cancelled")]
    Cancelled,

    /// An I/O failure that is not one of the more specific cases above: reading the child's
    /// streams, predicting or confirming artifacts, or similar.
    #[error("I/O error during the build")]
    Io(#[source] std::io::Error),

    /// A failure from `lilycore` — path handling, the VFS, or text conversion.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// A failure from `lilytool` — toolchain identification or capability probing.
    #[error(transparent)]
    Tool(#[from] lilytool::ToolError),

    /// The artifact cache could not do what was asked of it: the cache directory is unwritable, an
    /// entry could not be serialised, or a caller asked to cache a build that never ran. **Not**
    /// raised for an ordinary cache miss or a corrupt entry — both are recovered silently and
    /// logged at `warn`.
    #[error("the artifact cache at {path} could not complete the operation: {reason}")]
    Cache {
        /// The cache directory, or the specific entry directory, involved.
        path: VfsPath,
        /// What went wrong.
        reason: String,
    },

    /// `convert-ly` ran and exited non-zero. The user's input was unrecognisable to it; not a
    /// LilyForge defect (the exit-code policy of `lilyforge convert`, `docs/CLI.md`).
    #[error(
        "convert-ly ({binary}) exited with {}",
        .exit_code.map_or_else(|| "no exit code (killed by a signal)".to_owned(), |code| code.to_string())
    )]
    ConvertLyFailed {
        /// The `convert-ly` binary that was run.
        binary: VfsPath,
        /// Its exit code, if it had one.
        exit_code: Option<i32>,
    },
}

impl From<lilycore::cancel::Cancelled> for BuildError {
    fn from(_: lilycore::cancel::Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Why a [`crate::cmdline::CommandLine`] could not be built from a [`crate::request::BuildRequest`].
///
/// Every variant names the offending option or path: a caller with several problems learns all of
/// them from one [`BuildError::Validation`], not one at a time as each is fixed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    /// A `-d` option this LilyPond does not support.
    #[error(
        "`-d{name}` is not supported by LilyPond {version}{}",
        .replacement.as_ref().map_or_else(String::new, |name| format!("; use `-d{name}` instead"))
    )]
    UnsupportedOption {
        /// The option's name, without the `-d`.
        name: String,
        /// The LilyPond version that was asked to accept it.
        version: LilyPondVersion,
        /// The option that replaced it, if one is known.
        replacement: Option<String>,
    },

    /// A backend this LilyPond's capabilities do not list.
    #[error(
        "backend `{backend}` is not available; this LilyPond supports: {}",
        .available.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
    )]
    UnsupportedBackend {
        /// The backend that was requested.
        backend: Backend,
        /// The backends the toolchain actually supports.
        available: Vec<Backend>,
    },

    /// A profile named both a backend and a format list, and they disagree.
    #[error(
        "backend `{backend}` does not produce format(s) {}; the format list must be derived from \
         the backend, not given independently",
        .formats.join(", ")
    )]
    BackendFormatMismatch {
        /// The requested backend.
        backend: Backend,
        /// The formats that were requested independently and do not match it.
        formats: Vec<String>,
    },

    /// An `include.paths` entry (or an explicit `-I`) that is not absolute.
    ///
    /// `docs/PROJECTS.md` records the measurement: LilyPond stores a relative `-I` verbatim and it
    /// resolves nothing, so a relative include path is refused here rather than silently doing
    /// nothing at build time.
    #[error("include path {path} is not absolute")]
    RelativeIncludePath {
        /// The offending path, exactly as given.
        path: camino::Utf8PathBuf,
    },

    /// The manifest's output directory would place build products outside the project.
    #[error("output directory {path} is outside the project root")]
    OutputOutsideProject {
        /// The resolved, offending path.
        path: VfsPath,
    },

    /// The request's entry point has no resolved path in [`crate::request::BuildRequest::paths`].
    ///
    /// Not an option, backend or path problem, but reported through the same channel because it is,
    /// like them, a reason the build cannot proceed and every problem in a request should be
    /// learned about at once. A well-formed request never hits this: it means whatever built the
    /// request did not resolve the entry through the `ProjectIndex` it came from.
    #[error("the request's entry point has no resolved path")]
    EntryPathUnresolved,
}
