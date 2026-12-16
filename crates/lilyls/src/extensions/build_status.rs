// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyforge/buildStatus`: a snapshot of a document's build state, backed by
//! [`lilybuild::TargetStatus`] — see `crate::extensions`'s own documentation for why this is a
//! push (`record_build_status`) rather than `LanguageServer` owning a `Scheduler` itself.

use std::time::UNIX_EPOCH;

use crate::negotiate;
use crate::server::LanguageServer;

/// `lilyforge/buildStatus`'s request parameters: which document to report on.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildStatusParams {
    /// The document whose build target's status is being asked about.
    pub text_document: lsp_types::TextDocumentIdentifier,
}

/// A wire-stable mirror of [`lilybuild::BuildStatus`]'s variants, without carrying
/// [`lilybuild::BuildStatus::NotRun`]'s `reason` string — a `lilyforge/*` response's own versioning
/// is what a future incompatible shape change should use, not folding an internal diagnostic string
/// into the wire contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BuildStatusKind {
    /// Exit `0`, no diagnostics.
    Succeeded,
    /// Exit `0`, with diagnostics.
    SucceededWithWarnings,
    /// A non-zero exit, or at least one error diagnostic.
    Failed,
    /// The build exceeded its timeout.
    TimedOut,
    /// The build was cancelled.
    Cancelled,
    /// The build did not run at all.
    NotRun,
}

impl From<&lilybuild::BuildStatus> for BuildStatusKind {
    fn from(status: &lilybuild::BuildStatus) -> Self {
        match status {
            lilybuild::BuildStatus::Succeeded => Self::Succeeded,
            lilybuild::BuildStatus::SucceededWithWarnings => Self::SucceededWithWarnings,
            lilybuild::BuildStatus::Failed => Self::Failed,
            lilybuild::BuildStatus::TimedOut => Self::TimedOut,
            lilybuild::BuildStatus::Cancelled => Self::Cancelled,
            lilybuild::BuildStatus::NotRun { .. } => Self::NotRun,
        }
    }
}

/// A wire-stable mirror of [`lilybuild::CacheOutcome`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CacheOutcomeKind {
    /// Served from the artifact cache without running the toolchain.
    Hit,
    /// The toolchain actually ran.
    Miss,
}

impl From<lilybuild::CacheOutcome> for CacheOutcomeKind {
    fn from(outcome: lilybuild::CacheOutcome) -> Self {
        match outcome {
            lilybuild::CacheOutcome::Hit => Self::Hit,
            lilybuild::CacheOutcome::Miss => Self::Miss,
        }
    }
}

/// The most recently completed dispatch for a target, mirroring [`lilybuild::LastDispatch`] on
/// the wire.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastBuildStatus {
    /// How the build ended.
    pub status: BuildStatusKind,
    /// Whether it was served from the cache or an actual toolchain run.
    pub cache: CacheOutcomeKind,
    /// When this was recorded, as Unix milliseconds — plain LSP wire types carry no
    /// [`std::time::SystemTime`], and milliseconds are what every LSP client-side clock already
    /// works in.
    pub recorded_at_unix_ms: u64,
}

/// `lilyforge/buildStatus`'s response: [`crate::extensions::EXTENSIONS_VERSION`], whether a round
/// is dispatched right now, and the most recently completed dispatch, if any.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildStatusResult {
    /// The `lilyforge/*` wire version this response's shape follows.
    pub version: u32,
    /// Whether a build round for this document's target is dispatched right now.
    pub in_flight: bool,
    /// The most recently completed dispatch, if this target has ever finished one that
    /// `apps/lilyls-server` reported via [`LanguageServer::record_build_status`].
    pub last: Option<LastBuildStatus>,
}

impl LanguageServer {
    /// Records `status` as `uri`'s target's current state — called by whichever driver owns a
    /// [`lilybuild::Scheduler`] (`apps/lilyls-server`), not derived here. A `uri` that does not
    /// resolve to a tracked file is a silent no-op: nothing has opened it, so nothing will ever
    /// query its status either.
    pub fn record_build_status(&mut self, uri: &lsp_types::Uri, status: lilybuild::TargetStatus) {
        let Ok(path) = negotiate::uri_to_vfs_path(uri) else {
            return;
        };
        let Some(file) = self.workspace.vfs().existing_file_id(&path) else {
            return;
        };
        self.build_status.insert(file, status);
    }

    /// `lilyforge/buildStatus`: never blocks, never triggers a build, and always answers — a
    /// document with no recorded status yet reports `in_flight: false, last: None`, not an error,
    /// matching [`lilybuild::Scheduler::status`]'s own "never blocks" contract.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn build_status(&self, params: BuildStatusParams) -> BuildStatusResult {
        let default = BuildStatusResult {
            version: super::EXTENSIONS_VERSION,
            in_flight: false,
            last: None,
        };
        let Ok(path) = negotiate::uri_to_vfs_path(&params.text_document.uri) else {
            return default;
        };
        let Some(file) = self.workspace.vfs().existing_file_id(&path) else {
            return default;
        };
        let Some(status) = self.build_status.get(&file) else {
            return default;
        };
        BuildStatusResult {
            version: super::EXTENSIONS_VERSION,
            in_flight: status.in_flight,
            last: status.last.as_ref().map(to_wire_last),
        }
    }
}

fn to_wire_last(last: &lilybuild::LastDispatch) -> LastBuildStatus {
    let recorded_at_unix_ms = last
        .recorded_at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        });
    LastBuildStatus {
        status: BuildStatusKind::from(&last.status),
        cache: CacheOutcomeKind::from(last.cache),
        recorded_at_unix_ms,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::time::SystemTime;

    use lilycore::vfs::{Vfs, VfsPath};

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    fn opened_server() -> (LanguageServer, lsp_types::Uri) {
        let (vfs, fs) = Vfs::in_memory();
        let path = VfsPath::new("/score.ly").expect("valid path");
        fs.insert_str(path.clone(), "{ c4 }");
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        server
            .initialize(test_support::fake_initialize_params())
            .expect("first initialize succeeds");
        server.initialized();
        let uri = negotiate::vfs_path_to_uri(&path).expect("path converts to a URI");
        server.did_open(test_support::fake_did_open(uri.as_str(), "{ c4 }"));
        (server, uri)
    }

    #[test]
    fn a_document_with_no_recorded_status_reports_nothing_in_flight() {
        let (server, uri) = opened_server();
        let result = server.build_status(BuildStatusParams {
            text_document: lsp_types::TextDocumentIdentifier { uri },
        });
        assert_eq!(result.version, super::super::EXTENSIONS_VERSION);
        assert!(!result.in_flight);
        assert!(result.last.is_none());
    }

    #[test]
    fn a_recorded_status_round_trips_onto_the_wire_shape() {
        let (mut server, uri) = opened_server();
        let status = lilybuild::TargetStatus {
            in_flight: true,
            last: Some(lilybuild::LastDispatch {
                status: lilybuild::BuildStatus::SucceededWithWarnings,
                cache: lilybuild::CacheOutcome::Miss,
                recorded_at: SystemTime::now(),
            }),
        };
        server.record_build_status(&uri, status);

        let result = server.build_status(BuildStatusParams {
            text_document: lsp_types::TextDocumentIdentifier { uri },
        });
        assert!(result.in_flight);
        let last = result.last.expect("a status was recorded");
        assert_eq!(last.status, BuildStatusKind::SucceededWithWarnings);
        assert_eq!(last.cache, CacheOutcomeKind::Miss);
    }
}
