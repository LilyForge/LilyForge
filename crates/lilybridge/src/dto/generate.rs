// SPDX-License-Identifier: MIT OR Apache-2.0

//! The project-generation half of the `project` domain (`docs/PROJECT-GENERATION.md`).
//!
//! Unlike most domains, the specification and the generated project are carried as
//! [`lilyproject::instrumentation`]'s own types rather than mirrored field by field: they are
//! already a versioned, kebab-case, `deny_unknown_fields` wire format — the same one
//! `instrumentation.toml` and `lilyforge project generate --json` use — and a mirror would be a
//! second copy of a schema whose whole point is to exist once. `lilyproject`'s `schema` feature
//! derives `JsonSchema` on them for exactly this.

use lilyproject::instrumentation::{
    EnsembleSpec, Family, GeneratedProject, InstrumentSpec, SpecProblem,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `project/instrumentation-catalog`'s answer: everything the wizard offers to choose from.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct InstrumentationCatalogDto {
    /// The instrument catalogue, in score order within each family.
    pub instruments: Vec<CatalogInstrumentDto>,
    /// The presets, in a fixed order.
    pub presets: Vec<PresetDto>,
    /// Every clef name a specification may use.
    pub clefs: Vec<String>,
    /// Every predefined string tuning, without its `-tuning` suffix.
    pub tunings: Vec<String>,
    /// Every paper size.
    pub paper_sizes: Vec<String>,
    /// Every General MIDI instrument name LilyPond knows.
    pub midi_instruments: Vec<String>,
    /// Every note-name language, per embedded LilyPond release.
    pub languages: Vec<ReleaseLanguagesDto>,
    /// The oldest release generated source is verified against, and the default `\version`.
    pub oldest_lilypond: String,
    /// The specification format version this bridge reads.
    pub spec_version: u32,
}

/// One catalogue instrument.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CatalogInstrumentDto {
    /// The entry's id.
    pub id: String,
    /// Its family.
    pub family: Family,
    /// The instrument, ready to add to a specification.
    pub spec: InstrumentSpec,
}

/// One preset.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PresetDto {
    /// Its id.
    pub id: String,
    /// Its display name.
    pub name: String,
    /// A one-line description.
    pub description: String,
    /// The specification it starts from.
    pub spec: EnsembleSpec,
}

/// The note-name languages one embedded release defines.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ReleaseLanguagesDto {
    /// The release, `2.24.4`.
    pub release: String,
    /// Its languages, sorted.
    pub languages: Vec<String>,
}

/// `project/generate-preview`, `project/generate` and `project/generate-validate`'s params.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GenerateParamsDto {
    /// The specification.
    pub spec: EnsembleSpec,
    /// The destination folder, absolute. Optional for a preview and a validation; required to
    /// create.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub into: Option<String>,
    /// Whether to write the specification into the project as `instrumentation.toml`.
    #[serde(default)]
    pub save_spec: bool,
}

/// Why a destination cannot receive a project.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DestinationProblemDto {
    /// `project.create.not-empty`, `project.create.parent-missing`, …
    pub code: String,
    /// What is wrong, naming the path.
    pub message: String,
}

/// `project/generate-preview`'s answer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GeneratePreviewDto {
    /// Every problem the specification has, errors first.
    pub problems: Vec<SpecProblem>,
    /// The project, when the specification has no errors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<GeneratedProject>,
    /// Why `into` cannot receive the project right now, when it cannot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub destination: Option<DestinationProblemDto>,
}

/// `project/generate`'s answer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GenerateResultDto {
    /// Whether the project now exists at `root`.
    pub created: bool,
    /// The project root, absolute.
    pub root: String,
    /// Every file written, absolute. Empty when nothing was.
    pub files: Vec<String>,
    /// The specification's problems: its warnings when created, everything when refused for them.
    pub problems: Vec<SpecProblem>,
    /// Why the destination refused the project, when it did. Nothing was written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<DestinationProblemDto>,
}

/// How one validation build ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ValidationStatusDto {
    /// Compiled with no warning.
    Succeeded,
    /// Compiled, with warnings.
    SucceededWithWarnings,
    /// LilyPond reported errors.
    Failed,
    /// It ran out of time, was cancelled or could not start; `detail` says which.
    NotCompleted,
}

/// One representative target, built.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ValidationBuildDto {
    /// The entry file, relative to the project root.
    pub entry: String,
    /// The target's display name.
    pub name: String,
    /// `score`, `study-score` or `part`.
    pub role: String,
    /// How it ended.
    pub status: ValidationStatusDto,
    /// Error diagnostics.
    pub errors: usize,
    /// Warning diagnostics.
    pub warnings: usize,
    /// The first few diagnostic messages, as LilyPond wrote them.
    pub messages: Vec<String>,
    /// Why it did not complete, when it did not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// How long it took, in milliseconds.
    pub duration_ms: u64,
}

/// `project/generate-validate`'s answer.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GenerateValidationDto {
    /// The specification's problems. When any is an error nothing was built.
    pub problems: Vec<SpecProblem>,
    /// The LilyPond that built them, when one was resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toolchain: Option<String>,
    /// One build per representative target: the default score and the first part.
    pub builds: Vec<ValidationBuildDto>,
}
