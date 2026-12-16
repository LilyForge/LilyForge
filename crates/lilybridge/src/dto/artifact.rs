// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `artifact` domain: build outputs as first-class objects with provenance, and the `platform`
//! actions that act on them.
//!
//! # Why the index is the build history, not the output directory
//!
//! The Artifact Manager is backed by `lilybuild` outcomes, not by rescanning arbitrary output
//! directories in the frontend. A directory scan cannot say which target, profile or LilyPond
//! produced a file, cannot tell a current artifact from one left behind by a build two versions
//! ago, and would hand the frontend absolute paths — which the artifact-handle mechanism exists
//! precisely to avoid. So every row here comes from a build this session recorded, and the only
//! path a client ever sees is one it asked the backend to resolve for a named action.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::build::{ArtifactKindDto, BuildStatusDto};

/// How an artifact stands relative to the build history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ArtifactStateDto {
    /// Produced by this target's most recent build, and still on disk.
    Current,
    /// Produced by an earlier build of the same target, which has since been rebuilt.
    Superseded,
    /// Recorded by a build but no longer on disk — cleaned, or removed outside LilyForge.
    Missing,
}

/// One artifact, with everything needed to identify, judge and act on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactRecordDto {
    /// The opaque handle — the same token [`crate::dto::build::ArtifactHandleDto::id`] carries, so
    /// an artifact listed here can be previewed with the machinery the preview already uses.
    pub id: String,
    /// Its file name. Never the absolute path: a client that needs one asks
    /// `platform/reveal`/`platform/open`/`platform/export` to act on the handle instead.
    pub name: String,
    /// What kind of artifact it is.
    pub kind: ArtifactKindDto,
    /// Its format, e.g. `svg`.
    pub format: String,
    /// Its size in bytes, as the build recorded it.
    pub size: u64,
    /// Whether it is current, superseded or gone.
    pub state: ArtifactStateDto,
    /// Which build produced it.
    pub build_id: String,
    /// When that build started, in milliseconds since the Unix epoch.
    pub built_at_unix_ms: u64,
    /// How that build ended.
    pub status: BuildStatusDto,
    /// The target it belongs to, as a [`lilyproject::target::BuildTargetId::key`].
    pub target_id: String,
    /// The entry point's declared name.
    pub entry_name: String,
    /// The profile the build used.
    pub profile: String,
    /// The output role the manifest declares for the entry point, when it declares one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    /// The LilyPond that produced it.
    pub toolchain_version: String,
    /// That LilyPond's executable.
    pub toolchain_binary: String,
    /// How many diagnostics the producing build reported, so a row can link to them without the
    /// client re-deriving the count.
    pub diagnostic_count: usize,
}

/// Parameters for `artifact/list`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactListParamsDto {
    /// Restrict to one target, by [`lilyproject::target::BuildTargetId::key`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target_id: Option<String>,
    /// Restrict to one format, e.g. `svg`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub format: Option<String>,
    /// Include artifacts a later build of the same target has superseded. `false` by default: the
    /// question "what did my project produce?" is about current output.
    #[serde(default)]
    pub include_superseded: bool,
    /// At most this many rows, newest build first. The Artifact Manager virtualises, and a
    /// headless caller can page.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub limit: Option<usize>,
}

/// `artifact/list`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactListDto {
    /// The artifacts, newest build first.
    pub artifacts: Vec<ArtifactRecordDto>,
    /// How many matched before `limit` truncated the list.
    pub total: usize,
    /// The project's output directory, so a client can name it in a "clean this" confirmation
    /// without guessing.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub output_dir: Option<String>,
}

/// What a clean would remove, or what one did remove.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactCleanResultDto {
    /// Whether anything was actually deleted. A preview reports `false` and lists what *would* go.
    pub applied: bool,
    /// The files, by name, that were (or would be) removed.
    pub removed: Vec<String>,
    /// Their combined size in bytes.
    pub bytes: u64,
    /// The directory the clean was scoped to.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub output_dir: Option<String>,
}

/// Parameters for `artifact/clean`.
///
/// Scoped and confirmed, never blanket: `apply` defaults to `false`, so the first call is always a
/// preview and a client has something concrete to confirm against.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ArtifactCleanParamsDto {
    /// Restrict to one target's outputs. Absent cleans every artifact this session recorded.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target_id: Option<String>,
    /// Actually delete. `false` previews.
    #[serde(default)]
    pub apply: bool,
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_clean_defaults_to_a_preview_rather_than_a_deletion() {
        let params = ArtifactCleanParamsDto::default();
        assert!(!params.apply);
    }

    #[test]
    fn a_listing_defaults_to_current_output_only() {
        let params = ArtifactListParamsDto::default();
        assert!(!params.include_superseded);
    }
}
