// SPDX-License-Identifier: MIT OR Apache-2.0

//! What can go wrong while opening or maintaining a project.
//!
//! Most of what a real project throws at this crate is not a failure at all: a manifest with a
//! typo is [`crate::manifest::Manifest`] plus diagnostics, a missing `\include` is
//! [`crate::include::UnresolvedInclude`], and a cycle is a warning. [`ProjectError`] is reserved
//! for the smaller set of things that genuinely stop an operation — a root that does not exist, a
//! session file that cannot be written, a template that was never registered.

use lilycore::error::CoreError;
use lilycore::vfs::VfsPath;
use lilytool::error::ToolError;

/// The result of a `lilyproject` operation.
pub type Result<T> = std::result::Result<T, ProjectError>;

/// Everything that can go wrong inside `lilyproject`.
///
/// One variant per genuine failure mode, each naming the path involved, following the house style
/// of [`CoreError`] and [`ToolError`]. There is no catch-all carrying only a `String`.
#[derive(Debug, thiserror::Error)]
pub enum ProjectError {
    /// The project or workspace root does not exist.
    #[error("no such directory: {path}")]
    RootNotFound {
        /// The path that was opened.
        path: VfsPath,
    },

    /// The root exists but is not a directory.
    #[error("{path} is not a directory")]
    NotADirectory {
        /// The path that was opened.
        path: VfsPath,
    },

    /// `lilyforge.toml` is not syntactically valid TOML.
    ///
    /// The one manifest failure that is not tolerated and returned as a diagnostic instead — see
    /// [`crate::manifest`]'s module documentation for why.
    #[error("{path} is not valid TOML: {reason}")]
    ManifestUnparseable {
        /// The manifest that could not be parsed at all.
        path: VfsPath,
        /// The parser's own message.
        reason: String,
    },

    /// A workspace scan exceeded its configured file-count or depth bound.
    #[error("the scan of {root} exceeded its {kind} limit of {limit}")]
    WalkLimitExceeded {
        /// The root being scanned.
        root: VfsPath,
        /// Which bound was hit.
        kind: WalkLimitKind,
        /// The configured bound.
        limit: usize,
    },

    /// The session file could not be written.
    #[error("cannot write the session file at {path}")]
    SessionWriteFailed {
        /// Where the write was attempted.
        path: VfsPath,
        /// The underlying I/O failure.
        #[source]
        source: std::io::Error,
    },

    /// The user's list of trusted projects could not be read or written.
    #[error("cannot update the list of trusted projects at {path}")]
    TrustStoreFailed {
        /// Where the list is kept.
        path: VfsPath,
        /// The underlying I/O failure.
        #[source]
        source: std::io::Error,
    },

    /// `lilyforge project new --template <ID>` named a template that does not exist.
    #[error("no template named `{id}`")]
    TemplateNotFound {
        /// The id that was requested.
        id: String,
    },

    /// `lilyforge project new` was asked to instantiate into a directory that is not empty.
    #[error("{path} is not empty")]
    TargetNotEmpty {
        /// The refused target directory.
        path: VfsPath,
    },

    /// The operation was cancelled through its [`CancellationToken`](lilycore::cancel::CancellationToken).
    #[error("cancelled")]
    Cancelled,

    /// A failure from `lilycore` — path handling, the VFS, text or configuration.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// A failure from `lilytool` — toolchain discovery or capability probing.
    #[error(transparent)]
    Tool(#[from] ToolError),
}

impl From<lilycore::cancel::Cancelled> for ProjectError {
    fn from(_: lilycore::cancel::Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Which bound a workspace walk exceeded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WalkLimitKind {
    /// Too many files.
    Files,
    /// Too deep a directory tree.
    Depth,
}

impl std::fmt::Display for WalkLimitKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Files => "file-count",
            Self::Depth => "depth",
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn messages_follow_house_style() {
        let path = VfsPath::new("/tmp/x").expect("absolute");
        let messages = [
            ProjectError::RootNotFound { path: path.clone() }.to_string(),
            ProjectError::NotADirectory { path: path.clone() }.to_string(),
            ProjectError::TemplateNotFound {
                id: "solo".to_owned(),
            }
            .to_string(),
        ];
        for message in messages {
            assert!(
                message.chars().next().is_some_and(|c| !c.is_uppercase()),
                "{message:?} should start lower-case"
            );
            assert!(
                !message.ends_with('.'),
                "{message:?} should not end with a full stop"
            );
        }
    }

    #[test]
    fn cancelled_converts_from_the_core_cancellation_error() {
        let error: ProjectError = lilycore::cancel::Cancelled.into();
        assert!(matches!(error, ProjectError::Cancelled));
    }
}
