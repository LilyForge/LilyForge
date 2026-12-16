// SPDX-License-Identifier: MIT OR Apache-2.0

//! Wire projections for the Rust-owned dirty-buffer recovery journal.

use lilyproject::recovery::{
    DiskRelationship, RecoveredBuffer, RecoveryCandidate, RecoveryDisposition, RecoveryEntryId,
    RecoveryLineEnding, RecoveryStartup, SessionExitState,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Parameters for `recovery/record`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub struct RecoveryRecordParamsDto {
    /// Project-relative source path.
    pub path: String,
    /// Monaco model generation.
    pub generation: u64,
    /// Whether the disk source carried a UTF-8 BOM.
    pub has_bom: bool,
    /// Source line ending.
    pub line_ending: RecoveryLineEndingDto,
    /// Complete current editor text.
    pub text: String,
}

/// Line-ending metadata on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryLineEndingDto {
    /// Line feed.
    Lf,
    /// Carriage return plus line feed.
    CrLf,
    /// Legacy carriage-return terminators.
    Cr,
}

impl From<RecoveryLineEndingDto> for RecoveryLineEnding {
    fn from(value: RecoveryLineEndingDto) -> Self {
        match value {
            RecoveryLineEndingDto::Lf => Self::Lf,
            RecoveryLineEndingDto::CrLf => Self::CrLf,
            RecoveryLineEndingDto::Cr => Self::Cr,
        }
    }
}

impl From<RecoveryLineEnding> for RecoveryLineEndingDto {
    fn from(value: RecoveryLineEnding) -> Self {
        match value {
            RecoveryLineEnding::Lf => Self::Lf,
            RecoveryLineEnding::CrLf => Self::CrLf,
            RecoveryLineEnding::Cr => Self::Cr,
        }
    }
}

/// Parameters identifying one opaque recovery entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecoveryIdParamsDto {
    /// Opaque recovery id returned by `recovery/status`.
    pub id: String,
}

/// Parameters for an explicit recovery export.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecoveryExportParamsDto {
    /// Opaque recovery id.
    pub id: String,
    /// User-selected destination path.
    pub path: String,
}

/// One backend-owned local-state target shown before reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LocalStateResetItemDto {
    /// Stable resource label for localisation/presentation.
    pub resource: String,
    /// Exact local path affected by reset.
    pub path: String,
}

/// Preview of the exact application-owned state a reset would remove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LocalStateResetPreviewDto {
    /// Existing resources that would be removed now.
    pub items: Vec<LocalStateResetItemDto>,
    /// Recovery is deliberately outside reset scope.
    pub preserves_recovery: bool,
    /// User project directories are deliberately outside reset scope.
    pub preserves_projects: bool,
}

/// Result of an explicitly confirmed local-state reset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct LocalStateResetResultDto {
    /// Targets removed successfully.
    pub removed: Vec<LocalStateResetItemDto>,
    /// Per-target failures; an empty list means the reset completed.
    pub failures: Vec<String>,
    /// The running process still owns in-memory state and should be restarted.
    pub restart_required: bool,
}

/// Current disk relationship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum DiskRelationshipDto {
    /// Disk matches the saved base.
    Unchanged,
    /// Disk diverged from the saved base.
    Changed,
    /// Disk file is absent.
    Missing,
    /// Disk file cannot be read.
    Inaccessible,
}

impl From<DiskRelationship> for DiskRelationshipDto {
    fn from(value: DiskRelationship) -> Self {
        match value {
            DiskRelationship::Unchanged => Self::Unchanged,
            DiskRelationship::Changed => Self::Changed,
            DiskRelationship::Missing => Self::Missing,
            DiskRelationship::Inaccessible => Self::Inaccessible,
        }
    }
}

/// Recovery lifecycle state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryDispositionDto {
    /// Awaiting a choice.
    Pending,
    /// Restored into a dirty buffer.
    Restored,
    /// Exported as a copy.
    Exported,
    /// Deferred.
    Deferred,
}

impl From<RecoveryDisposition> for RecoveryDispositionDto {
    fn from(value: RecoveryDisposition) -> Self {
        match value {
            RecoveryDisposition::Pending => Self::Pending,
            RecoveryDisposition::Restored => Self::Restored,
            RecoveryDisposition::Exported => Self::Exported,
            RecoveryDisposition::Deferred => Self::Deferred,
        }
    }
}

/// Previous process exit state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SessionExitStateDto {
    /// Required state was flushed.
    Clean,
    /// A running marker remained.
    Unclean,
    /// No trustworthy marker was found.
    Unknown,
}

impl From<SessionExitState> for SessionExitStateDto {
    fn from(value: SessionExitState) -> Self {
        match value {
            SessionExitState::Clean => Self::Clean,
            SessionExitState::Unclean => Self::Unclean,
            SessionExitState::Unknown => Self::Unknown,
        }
    }
}

/// Metadata for one protected buffer; source text is returned only by `recovery/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecoveryEntryDto {
    /// Opaque stable identity.
    pub id: String,
    /// Project root needed for explicit restoration.
    pub project_root: String,
    /// Project-relative source path.
    pub path: String,
    /// Capture time as Unix milliseconds.
    pub captured_unix_ms: u64,
    /// Editor generation.
    pub generation: u64,
    /// BOM metadata.
    pub has_bom: bool,
    /// Line-ending metadata.
    pub line_ending: RecoveryLineEndingDto,
    /// Relationship with disk now.
    pub disk_relationship: DiskRelationshipDto,
    /// Current lifecycle state.
    pub disposition: RecoveryDispositionDto,
}

impl RecoveryEntryDto {
    /// Project a domain candidate without exposing source text.
    #[must_use]
    pub fn from_candidate(candidate: &RecoveryCandidate) -> Self {
        Self::from_buffer(&candidate.buffer, candidate.disk_relationship)
    }

    fn from_buffer(buffer: &RecoveredBuffer, relationship: DiskRelationship) -> Self {
        Self {
            id: buffer.id.as_str().to_owned(),
            project_root: buffer.project_root.clone(),
            path: buffer.relative_path.clone(),
            captured_unix_ms: buffer.captured_unix_ms,
            generation: buffer.generation,
            has_bom: buffer.has_bom,
            line_ending: buffer.line_ending.into(),
            disk_relationship: relationship.into(),
            disposition: buffer.disposition.into(),
        }
    }
}

/// Result of `recovery/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecoveryStatusDto {
    /// Previous process exit state.
    pub previous_exit: SessionExitStateDto,
    /// Whether automatic restoration/nonessential caches are disabled.
    pub safe_mode: bool,
    /// How many times in a row a process has started right after an unclean exit.
    pub consecutive_unclean_starts: u32,
    /// Whether the shell should offer a visible **Start in Safe Mode** route, rather than only
    /// document the `--safe-mode` flag — computed once here so the frontend never re-derives the
    /// threshold itself.
    pub suggest_safe_mode: bool,
    /// Persistent protection failure, if journal startup failed.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub protection_error: Option<String>,
    /// Independently valid protected entries.
    pub entries: Vec<RecoveryEntryDto>,
}

impl RecoveryStatusDto {
    /// Assemble status from Rust-owned startup facts and candidates.
    #[must_use]
    pub fn new(
        startup: RecoveryStartup,
        protection_error: Option<String>,
        entries: &[RecoveryCandidate],
    ) -> Self {
        Self {
            previous_exit: startup.previous_exit.into(),
            safe_mode: startup.safe_mode,
            consecutive_unclean_starts: startup.consecutive_unclean_starts,
            suggest_safe_mode: startup.should_suggest_safe_mode(),
            protection_error,
            entries: entries
                .iter()
                .map(RecoveryEntryDto::from_candidate)
                .collect(),
        }
    }
}

/// Result of `recovery/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecoveryReadResultDto {
    /// Entry metadata.
    pub entry: RecoveryEntryDto,
    /// Exact protected editor text.
    pub text: String,
}

impl RecoveryReadResultDto {
    /// Project a full entry and its current relationship.
    #[must_use]
    pub fn from_buffer(buffer: RecoveredBuffer, relationship: DiskRelationship) -> Self {
        Self {
            entry: RecoveryEntryDto::from_buffer(&buffer, relationship),
            text: buffer.text,
        }
    }
}

/// Parse an opaque wire id into the domain newtype without exposing its representation through a
/// public constructor.
#[must_use]
pub fn recovery_id(value: &str) -> Option<RecoveryEntryId> {
    RecoveryEntryId::from_opaque(value)
}
