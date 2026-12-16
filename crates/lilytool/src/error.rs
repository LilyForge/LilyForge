// SPDX-License-Identifier: MIT OR Apache-2.0

//! What can go wrong while looking for LilyPond.
//!
//! # Most of these are normal
//!
//! A `PATH` entry that shadows something unrelated, a machine with no LilyPond at all, a data tree
//! that a partial uninstall left behind — none of these is exceptional, and none of them aborts
//! discovery. [`ToolError`] exists so that each can be *reported* precisely, named by path, and
//! then either surfaced to the user or recorded as a rejected candidate and stepped over. See
//! [`crate::discovery`] for which is which.
//!
//! The one thing that is genuinely a failure is having no usable toolchain when one is required,
//! and that is the caller's judgement rather than this module's: `apps/lilyforge-cli` turns it into
//! exit code `3` and a message naming the platform's installation instructions.

use std::time::Duration;

use camino::Utf8PathBuf;
use lilycore::error::CoreError;
use lilycore::vfs::VfsPath;

use crate::identify::LilyPondVersion;

/// The result of a `lilytool` operation.
pub type Result<T> = std::result::Result<T, ToolError>;

/// Everything that can go wrong inside `lilytool`.
///
/// One variant per genuine failure mode, each naming the path involved, following the house style
/// of [`CoreError`]. There is no catch-all carrying only a `String`: a failure that does not fit a
/// variant is one this crate has not thought about, and adding the variant is the fix.
#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    /// No LilyPond installation was found anywhere discovery looked.
    ///
    /// Carries how many candidates were considered and rejected, so that the difference between
    /// "nothing on this machine looks like LilyPond" and "four things did and none of them worked"
    /// is visible without turning on logging.
    #[error(
        "no usable LilyPond installation found; {considered} candidate(s) were considered and \
         {rejected} rejected"
    )]
    NotFound {
        /// How many candidate paths existed and were regular files.
        considered: usize,
        /// How many of those were probed and turned out to be unusable.
        rejected: usize,
    },

    /// A candidate exists and is executable, but is not LilyPond.
    ///
    /// The commonest cause is a `PATH` entry shadowing an unrelated program of the same name. The
    /// captured output is truncated: it is there to make the rejection explicable, not to be
    /// parsed.
    #[error("{path} is not LilyPond: {found}")]
    NotLilyPond {
        /// The candidate.
        path: VfsPath,
        /// What the probe saw instead, abbreviated.
        found: String,
    },

    /// A candidate is LilyPond, but older than this ecosystem supports.
    ///
    /// Reported rather than tolerated: `lilytool` degrades cleanly by naming the version it found
    /// and the one it needs, which is what lets the user act. See `docs/TOOLCHAIN.md`.
    #[error("{path} is LilyPond {found}, and LilyForge requires {minimum} or later")]
    UnsupportedVersion {
        /// The candidate.
        path: VfsPath,
        /// The version it reports.
        found: LilyPondVersion,
        /// The oldest version LilyForge supports.
        minimum: LilyPondVersion,
    },

    /// A probe invocation did not finish within its timeout and was killed.
    #[error("{path} did not answer within {}ms and was terminated", after.as_millis())]
    Timeout {
        /// The candidate.
        path: VfsPath,
        /// How long it was given.
        after: Duration,
    },

    /// A probe invocation was cancelled by its [`CancellationToken`][token] and the child was
    /// killed.
    ///
    /// [token]: lilycore::cancel::CancellationToken
    #[error("probing {path} was cancelled")]
    Cancelled {
        /// The candidate.
        path: VfsPath,
    },

    /// A candidate could not be executed at all.
    #[error("cannot execute {path}")]
    Spawn {
        /// The candidate.
        path: VfsPath,
        /// The operating system's reason.
        #[source]
        source: std::io::Error,
    },

    /// A candidate was refused before it was executed.
    ///
    /// The security boundary described in [`crate::discovery`]: `lilytool` executes only regular
    /// files, and only ones that a documented precedence layer produced.
    #[error("refusing to execute {path}: {reason}")]
    Refused {
        /// The candidate.
        path: VfsPath,
        /// Why it was refused.
        reason: RefusalReason,
    },

    /// LilyPond reported a data tree that is missing or does not look like one.
    ///
    /// `lilyparse`'s builtin database is extracted from `scm/`, and `groblens` writes its probe
    /// against the modules in it; a data tree that is absent or truncated has to be reported here
    /// rather than discovered three phases later.
    #[error("{path} reports a data tree at {datadir} that {reason}")]
    DatadirInvalid {
        /// The binary that reported it.
        path: VfsPath,
        /// The data tree it reported.
        datadir: Utf8PathBuf,
        /// What is wrong with it.
        reason: DatadirProblem,
    },

    /// The probe ran, exited, and produced output that could not be understood.
    ///
    /// Distinct from [`ToolError::NotLilyPond`]: this is LilyPond answering in a shape this crate
    /// does not recognise, which is what a future version changing its output would look like.
    #[error("cannot read the probe output of {path}: {reason}")]
    Probe {
        /// The candidate.
        path: VfsPath,
        /// Which part of the answer was missing or malformed.
        reason: ProbeProblem,
    },

    /// The capability cache could not be read or written.
    ///
    /// Never fatal in `lilytool`'s own use of the cache — a corrupt entry is deleted and re-probed
    /// with a `warn`, per `docs/TOOLCHAIN.md`. This variant is what the explicit cache API returns
    /// to a caller who asked to clear or rebuild it and wants to know whether that worked.
    #[error("the capability cache at {path} is unusable: {reason}")]
    Cache {
        /// The cache file or directory.
        path: VfsPath,
        /// What went wrong.
        reason: CacheProblem,
    },

    /// A `lilycore` operation failed.
    #[error(transparent)]
    Core(#[from] CoreError),
}

/// Why a candidate was refused without being executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RefusalReason {
    /// The path does not exist.
    Missing,
    /// The path exists but is a directory.
    IsDirectory,
    /// The path exists and is neither a regular file nor a link to one.
    NotARegularFile,
}

impl std::fmt::Display for RefusalReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "it does not exist",
            Self::IsDirectory => "it is a directory",
            Self::NotARegularFile => "it is not a regular file",
        })
    }
}

/// What is wrong with a reported data tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DatadirProblem {
    /// The directory does not exist.
    Missing,
    /// It exists but has no `scm/` subdirectory.
    NoScmDirectory,
    /// It exists but has no `ly/` subdirectory.
    NoLyDirectory,
    /// The path LilyPond printed is not absolute, so it cannot be resolved without knowing which
    /// directory LilyPond considered current.
    NotAbsolute,
}

impl std::fmt::Display for DatadirProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "does not exist",
            Self::NoScmDirectory => "has no `scm` subdirectory",
            Self::NoLyDirectory => "has no `ly` subdirectory",
            Self::NotAbsolute => "is not an absolute path",
        })
    }
}

/// Which part of a probe's answer was missing or malformed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProbeProblem {
    /// The sentinels delimiting the Scheme block were absent, so nothing could be located.
    NoSchemeBlock,
    /// The version line was not a Scheme list of three integers.
    UnreadableVersion,
    /// No data-tree line was present.
    MissingDatadir,
    /// The `ly:set-option` help block was absent or empty.
    NoOptionHelp,
}

impl std::fmt::Display for ProbeProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoSchemeBlock => "the delimited Scheme block is absent",
            Self::UnreadableVersion => "the version is not a list of three integers",
            Self::MissingDatadir => "no data-tree path was printed",
            Self::NoOptionHelp => "the `ly:set-option' help block is absent or empty",
        })
    }
}

/// What went wrong with a capability-cache file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CacheProblem {
    /// The file could not be read.
    Unreadable,
    /// The file is not the JSON document this crate writes.
    Malformed,
    /// The file could not be written or removed.
    NotWritable,
}

impl std::fmt::Display for CacheProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Unreadable => "it cannot be read",
            Self::Malformed => "it is not a capability-cache document",
            Self::NotWritable => "it cannot be written",
        })
    }
}

impl ToolError {
    /// Whether this error describes a candidate that simply is not a usable LilyPond.
    ///
    /// Discovery steps over these and records them as rejected candidates; anything else aborts
    /// the operation. The distinction is what makes "why isn't my LilyPond detected?" answerable
    /// rather than fatal.
    #[must_use]
    pub const fn is_candidate_rejection(&self) -> bool {
        matches!(
            self,
            Self::NotLilyPond { .. }
                | Self::UnsupportedVersion { .. }
                | Self::Timeout { .. }
                | Self::Spawn { .. }
                | Self::Refused { .. }
                | Self::DatadirInvalid { .. }
                | Self::Probe { .. }
        )
    }

    /// The path this error is about, when it is about one.
    #[must_use]
    pub const fn path(&self) -> Option<&VfsPath> {
        match self {
            Self::NotLilyPond { path, .. }
            | Self::UnsupportedVersion { path, .. }
            | Self::Timeout { path, .. }
            | Self::Cancelled { path }
            | Self::Spawn { path, .. }
            | Self::Refused { path, .. }
            | Self::DatadirInvalid { path, .. }
            | Self::Probe { path, .. }
            | Self::Cache { path, .. } => Some(path),
            Self::NotFound { .. } | Self::Core(_) => None,
        }
    }
}
