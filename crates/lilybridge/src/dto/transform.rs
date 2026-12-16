// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `transform` domain: wire projections of [`lilyparse::transform`].
//!
//! Positions are the bridge's usual zero-based UTF-16 [`RangeDto`]s, against the exact text each
//! change names by [`TransformChangeDto::base_revision`], so the editor applies the edits as they
//! come and a change against text that has moved on is refused rather than misplaced.

use lilyparse::music::transpose::SpellingPolicy;
use lilyparse::transform::{self as domain, catalog};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::diagnostic::RangeDto;

/// A spelling policy for `respell`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransformSpellingDto {
    /// Naturals, else sharps.
    Sharps,
    /// Naturals, else flats.
    Flats,
    /// Only double accidentals and accidentals on naturals are removed.
    Simplest,
}

/// Which tuplet command `wrap-tuplet` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransformTupletFormDto {
    /// `\tuplet 3/2`.
    Tuplet,
    /// `\times 2/3`.
    Times,
}

/// A scaffold for `wrap`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "scaffold", rename_all = "kebab-case")]
pub enum TransformScaffoldDto {
    /// `\relative`.
    Relative {
        /// The reference pitch; absent for the first note's own.
        #[serde(default)]
        reference: Option<String>,
    },
    /// `\transpose from to`.
    Transpose {
        /// First pitch.
        from: String,
        /// Second pitch.
        to: String,
    },
    /// `\repeat kind count`.
    Repeat {
        /// `volta`, `unfold`, `percent`, `tremolo` or `segno`.
        kind: String,
        /// The count.
        count: u32,
    },
    /// `\tag #'name`.
    Tag {
        /// The tag.
        name: String,
    },
    /// `\new Voice`.
    Voice {
        /// The voice name, if any.
        #[serde(default)]
        name: Option<String>,
    },
    /// `\new Context`.
    Context {
        /// The context type.
        context: String,
        /// Its name, if any.
        #[serde(default)]
        name: Option<String>,
    },
}

/// A transformation and its parameters. Mirrors [`domain::Operation`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "operation", rename_all = "kebab-case")]
pub enum TransformOperationDto {
    /// Transpose from one pitch to another.
    Transpose {
        /// First pitch.
        from: String,
        /// Second pitch.
        to: String,
    },
    /// Transpose by a named interval.
    TransposeInterval {
        /// `M3`, `-m2`.
        interval: String,
    },
    /// Remove `\relative` or `\fixed`.
    ToAbsolute,
    /// Wrap in `\relative`.
    ToRelative {
        /// The reference pitch.
        #[serde(default)]
        reference: Option<String>,
    },
    /// Change the note-name language.
    ChangeLanguage {
        /// The language.
        language: String,
    },
    /// Respell pitches.
    Respell {
        /// The policy.
        policy: TransformSpellingDto,
    },
    /// Scale durations.
    ScaleDurations {
        /// The factor.
        factor: String,
    },
    /// Write inherited durations.
    MakeDurationsExplicit,
    /// Remove repeated durations.
    RemoveRedundantDurations,
    /// Wrap in a tuplet.
    WrapTuplet {
        /// The ratio.
        ratio: String,
        /// The command.
        form: TransformTupletFormDto,
    },
    /// Remove a tuplet.
    UnwrapTuplet,
    /// Join tied notes.
    JoinTiedNotes,
    /// Split dotted notes.
    SplitDottedNotes,
    /// Extract a variable.
    ExtractVariable {
        /// Its name.
        name: String,
    },
    /// Inline a variable reference.
    InlineVariable {
        /// Remove the definition with its last use.
        #[serde(rename = "remove-definition", default)]
        remove_definition: bool,
    },
    /// Move a definition into an included file.
    MoveDefinition {
        /// The include path.
        include: String,
    },
    /// Wrap in a scaffold.
    Wrap {
        /// The scaffold.
        scaffold: TransformScaffoldDto,
    },
}

impl From<TransformOperationDto> for domain::Operation {
    fn from(value: TransformOperationDto) -> Self {
        use TransformOperationDto as D;
        match value {
            D::Transpose { from, to } => Self::Transpose { from, to },
            D::TransposeInterval { interval } => Self::TransposeInterval { interval },
            D::ToAbsolute => Self::ToAbsolute,
            D::ToRelative { reference } => Self::ToRelative { reference },
            D::ChangeLanguage { language } => Self::ChangeLanguage { language },
            D::Respell { policy } => Self::Respell {
                policy: match policy {
                    TransformSpellingDto::Sharps => SpellingPolicy::Sharps,
                    TransformSpellingDto::Flats => SpellingPolicy::Flats,
                    TransformSpellingDto::Simplest => SpellingPolicy::Simplest,
                },
            },
            D::ScaleDurations { factor } => Self::ScaleDurations { factor },
            D::MakeDurationsExplicit => Self::MakeDurationsExplicit,
            D::RemoveRedundantDurations => Self::RemoveRedundantDurations,
            D::WrapTuplet { ratio, form } => Self::WrapTuplet {
                ratio,
                form: match form {
                    TransformTupletFormDto::Tuplet => domain::TupletForm::Tuplet,
                    TransformTupletFormDto::Times => domain::TupletForm::Times,
                },
            },
            D::UnwrapTuplet => Self::UnwrapTuplet,
            D::JoinTiedNotes => Self::JoinTiedNotes,
            D::SplitDottedNotes => Self::SplitDottedNotes,
            D::ExtractVariable { name } => Self::ExtractVariable { name },
            D::InlineVariable { remove_definition } => Self::InlineVariable { remove_definition },
            D::MoveDefinition { include } => Self::MoveDefinition { include },
            D::Wrap { scaffold } => Self::Wrap(match scaffold {
                TransformScaffoldDto::Relative { reference } => {
                    domain::Scaffold::Relative { reference }
                }
                TransformScaffoldDto::Transpose { from, to } => {
                    domain::Scaffold::Transpose { from, to }
                }
                TransformScaffoldDto::Repeat { kind, count } => {
                    domain::Scaffold::Repeat { kind, count }
                }
                TransformScaffoldDto::Tag { name } => domain::Scaffold::Tag { name },
                TransformScaffoldDto::Voice { name } => domain::Scaffold::Voice { name },
                TransformScaffoldDto::Context { context, name } => {
                    domain::Scaffold::Context { context, name }
                }
            }),
        }
    }
}

/// One parameter of a transformation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformParameterDto {
    /// The field name in [`TransformOperationDto`].
    pub name: String,
    /// `pitch`, `interval`, `ratio`, `name`, `path`, `count`, `choice`, `flag` or `text`.
    pub kind: String,
    /// Whether it must be given.
    pub required: bool,
    /// The allowed values of a `choice`.
    pub choices: Vec<String>,
    /// An English label; the IDE localises by `name`.
    pub label: String,
}

/// One transformation, described.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformOperationInfoDto {
    /// The `operation` tag.
    pub id: String,
    /// `pitch`, `rhythm` or `structure`.
    pub family: String,
    /// An English title.
    pub title: String,
    /// `selection`, `cursor` or `document`.
    pub target: String,
    /// Whether it claims to preserve pitches, durations and moments.
    pub preserves_meaning: bool,
    /// Its parameters.
    pub parameters: Vec<TransformParameterDto>,
}

impl From<catalog::OperationInfo> for TransformOperationInfoDto {
    fn from(value: catalog::OperationInfo) -> Self {
        Self {
            id: value.id.to_owned(),
            family: value.family.to_owned(),
            title: value.title.to_owned(),
            target: target_name(value.target).to_owned(),
            preserves_meaning: value.preserves_meaning,
            parameters: value
                .parameters
                .into_iter()
                .map(|parameter| TransformParameterDto {
                    name: kebab(parameter.name),
                    kind: kind_name(parameter.kind).to_owned(),
                    required: parameter.required,
                    choices: parameter
                        .choices
                        .iter()
                        .map(|choice| (*choice).to_owned())
                        .collect(),
                    label: parameter.label.to_owned(),
                })
                .collect(),
        }
    }
}

/// `removeDefinition` → `remove-definition`: the bridge's field spelling.
fn kebab(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 2);
    for ch in name.chars() {
        if ch.is_ascii_uppercase() {
            out.push('-');
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

const fn kind_name(kind: catalog::ParameterKind) -> &'static str {
    use catalog::ParameterKind as K;
    match kind {
        K::Pitch => "pitch",
        K::Interval => "interval",
        K::Ratio => "ratio",
        K::Name => "name",
        K::Path => "path",
        K::Count => "count",
        K::Choice => "choice",
        K::Flag => "flag",
        K::Text => "text",
    }
}

const fn target_name(target: catalog::Target) -> &'static str {
    match target {
        catalog::Target::Selection => "selection",
        catalog::Target::Cursor => "cursor",
        catalog::Target::Document => "document",
    }
}

/// `transform/catalog`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformCatalogDto {
    /// Every transformation.
    pub operations: Vec<TransformOperationInfoDto>,
    /// The note-name languages of the release `database` names.
    pub languages: Vec<String>,
    /// The context types of that release, for `wrap` with a context.
    pub contexts: Vec<String>,
    /// The LilyPond release the lists come from.
    pub database: TransformDatabaseDto,
}

/// `transform/catalog`'s parameters: the document a dialog is about to transform, so the languages
/// and contexts it offers are those of the release that document's compilation unit is read with.
/// Absent or `null` for the release that applies with no document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformCatalogParamsDto {
    /// The document, project-relative.
    #[serde(default)]
    pub path: Option<String>,
    /// Unsaved buffers, read instead of the files.
    #[serde(default)]
    pub overlays: Vec<TransformOverlayDto>,
}

/// Where a transformation's LilyPond release came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransformDatabaseSourceDto {
    /// The `\version` of the compilation unit's entry document.
    EntryDirective,
    /// The entry has no `\version`: the active LilyPond installation.
    Toolchain,
    /// Neither: the newest release this build embeds.
    NewestEmbedded,
}

/// The LilyPond release a transformation's semantics are read against.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformDatabaseDto {
    /// The embedded release used.
    pub version: String,
    /// The release wanted, when one was named.
    pub requested: Option<String>,
    /// Where the wanted release came from.
    pub source: TransformDatabaseSourceDto,
    /// Whether the release used is the one wanted; `false` is an approximation to show.
    pub exact: bool,
    /// The entry document the release was read from, project-relative.
    pub entry: String,
}

/// An editor buffer whose text differs from the file on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformOverlayDto {
    /// Project-relative path.
    pub path: String,
    /// The buffer's text.
    pub content: String,
}

/// `transform/plan`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformPlanParamsDto {
    /// The document, project-relative.
    pub path: String,
    /// The selection, or an empty range at the cursor.
    pub selection: RangeDto,
    /// What to do.
    pub operation: TransformOperationDto,
    /// Unsaved buffers, which are read instead of the files.
    #[serde(default)]
    pub overlays: Vec<TransformOverlayDto>,
    /// The file compilation starts from; absent to use the project entry point that includes the
    /// document, or the document itself.
    #[serde(default)]
    pub entry: Option<String>,
}

/// One edit, against the change's base text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformEditDto {
    /// The range replaced.
    pub range: RangeDto,
    /// Its replacement.
    pub text: String,
}

/// The edits to one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformChangeDto {
    /// Project-relative path.
    pub path: String,
    /// Whether the change creates the file.
    pub created: bool,
    /// The fingerprint of the text the edits apply to; empty for a created file.
    pub base_revision: String,
    /// The edits, sorted, non-overlapping.
    pub edits: Vec<TransformEditDto>,
    /// The text after the edits.
    pub new_text: String,
}

/// Something a plan relies on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformNoteDto {
    /// `transform.assumption.<reason>`, for localisation.
    pub code: String,
    /// English text.
    pub message: String,
}

/// One disagreement verification found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformMismatchDto {
    /// The music it is in.
    pub root: String,
    /// The event's position in it.
    pub event: u32,
    /// What was claimed.
    pub expected: String,
    /// What the edited source means.
    pub found: String,
}

/// What re-analysis said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransformVerificationStateDto {
    /// Every compared fact matched the claim.
    Verified,
    /// A fact did not; the plan is not applied.
    Failed,
    /// Nothing contradicted it, not everything could be compared.
    Inconclusive,
    /// The transformation changes meaning deliberately.
    NotClaimed,
}

/// The verification of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformVerificationDto {
    /// The outcome.
    pub state: TransformVerificationStateDto,
    /// Events compared.
    pub events: u32,
    /// Why it was inconclusive, or what it changes when not claimed.
    pub reason: Option<String>,
    /// The disagreements, for `failed`.
    pub mismatches: Vec<TransformMismatchDto>,
}

impl From<&domain::Verification> for TransformVerificationDto {
    fn from(value: &domain::Verification) -> Self {
        let count = |events: usize| u32::try_from(events).unwrap_or(u32::MAX);
        match value {
            domain::Verification::Verified { events } => Self {
                state: TransformVerificationStateDto::Verified,
                events: count(*events),
                reason: None,
                mismatches: Vec::new(),
            },
            domain::Verification::Inconclusive { events, reason } => Self {
                state: TransformVerificationStateDto::Inconclusive,
                events: count(*events),
                reason: Some(reason.clone()),
                mismatches: Vec::new(),
            },
            domain::Verification::NotClaimed { reason } => Self {
                state: TransformVerificationStateDto::NotClaimed,
                events: 0,
                reason: Some(reason.clone()),
                mismatches: Vec::new(),
            },
            domain::Verification::Failed { mismatches } => Self {
                state: TransformVerificationStateDto::Failed,
                events: 0,
                reason: None,
                mismatches: mismatches
                    .iter()
                    .map(|mismatch| TransformMismatchDto {
                        root: mismatch.root.clone(),
                        event: count(mismatch.event),
                        expected: mismatch.expected.clone(),
                        found: mismatch.found.clone(),
                    })
                    .collect(),
            },
        }
    }
}

/// A planned transformation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformPlanDto {
    /// The operation id.
    pub operation: String,
    /// An English title.
    pub title: String,
    /// One line per fact.
    pub summary: Vec<String>,
    /// What it relies on.
    pub assumptions: Vec<TransformNoteDto>,
    /// The edits.
    pub changes: Vec<TransformChangeDto>,
    /// A unified diff with project-relative paths.
    pub diff: String,
    /// What re-analysis found.
    pub verification: TransformVerificationDto,
    /// Whether it may be applied.
    pub applicable: bool,
    /// Every document the plan was derived from — the changed ones and the ones only read — with
    /// the revision of the exact text read (an unsaved buffer included), then every include the
    /// unit depends on the absence of, with an empty revision. Applying the plan is refused if any
    /// of them differs now; a changed document's `base-revision` alone does not prove the plan
    /// still means what its preview showed.
    pub unit_revisions: Vec<TransformUnitRevisionDto>,
}

/// One document a plan was derived from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformUnitRevisionDto {
    /// Project-relative path.
    pub path: String,
    /// The revision of the text the plan read; empty when the plan depends on it not existing.
    pub revision: String,
}

/// Why a transformation declined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransformRefusalKindDto {
    /// The selection is not a supported region.
    UnsupportedSyntax,
    /// Its meaning cannot be established.
    AmbiguousSemantics,
    /// A parameter is invalid.
    InvalidParameter,
    /// Nothing would change.
    NothingToChange,
    /// A file to edit is outside the project.
    NotProjectOwned,
    /// A document changed since planning.
    StaleBase,
}

impl From<domain::RefusalKind> for TransformRefusalKindDto {
    fn from(value: domain::RefusalKind) -> Self {
        match value {
            domain::RefusalKind::UnsupportedSyntax => Self::UnsupportedSyntax,
            domain::RefusalKind::AmbiguousSemantics => Self::AmbiguousSemantics,
            domain::RefusalKind::InvalidParameter => Self::InvalidParameter,
            domain::RefusalKind::NothingToChange => Self::NothingToChange,
            domain::RefusalKind::NotProjectOwned => Self::NotProjectOwned,
            domain::RefusalKind::StaleBase => Self::StaleBase,
        }
    }
}

/// A refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformRefusalDto {
    /// The category.
    pub kind: TransformRefusalKindDto,
    /// `transform.refused.<reason>`, for localisation.
    pub code: String,
    /// English text.
    pub message: String,
    /// The document of the construct responsible.
    pub path: Option<String>,
    /// Its range.
    pub range: Option<RangeDto>,
}

/// `transform/plan`'s result: exactly one of `plan` and `refusal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformPlanResultDto {
    /// The plan.
    pub plan: Option<TransformPlanDto>,
    /// The refusal.
    pub refusal: Option<TransformRefusalDto>,
    /// The LilyPond release either was reached with.
    pub database: TransformDatabaseDto,
}

/// One file `transform/write` writes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformWriteFileDto {
    /// Project-relative path.
    pub path: String,
    /// The revision the content was planned from; empty for a file the plan creates.
    pub base_revision: String,
    /// The new content.
    pub content: String,
}

/// `transform/write`'s parameters: files the editor does not hold open, and the plan's other
/// dependencies the editor does not hold open either.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformWriteParamsDto {
    /// The files. May be empty, to verify `dependencies` only.
    pub files: Vec<TransformWriteFileDto>,
    /// `unit-revisions` entries for documents that are not open and not among `files`: each must
    /// still have that revision on disk (or, when empty, still not exist) both before anything is
    /// staged and again immediately before the files are committed.
    #[serde(default)]
    pub dependencies: Vec<TransformUnitRevisionDto>,
}

/// `transform/write`'s result: exactly one of `transaction`, `refusal` and `failure`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformWriteResultDto {
    /// The paths written: every file of the set, or none.
    pub written: Vec<String>,
    /// When written: the id to pass to `transform/rollback` if a later step fails, or to
    /// `transform/finalize` once the change is complete.
    pub transaction: Option<String>,
    /// Why nothing was written: a base or a dependency changed, or a planned new file exists now.
    pub refusal: Option<TransformRefusalDto>,
    /// Writing failed partway and was rolled back.
    pub failure: Option<TransformWriteFailureDto>,
}

/// A write that failed after it had begun replacing files.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformWriteFailureDto {
    /// The file whose write failed.
    pub path: String,
    /// The failure, in English.
    pub message: String,
    /// Whether every file already replaced was restored. When `false`, `unrestored` names what
    /// could not be, which the user must be told.
    pub restored: bool,
    /// Files left in an unknown state.
    pub unrestored: Vec<String>,
}

/// `transform/rollback` and `transform/finalize` parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformTransactionParamsDto {
    /// The id `transform/write` returned.
    pub transaction: String,
}

/// `transform/rollback`'s result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformRollbackResultDto {
    /// Whether every file written is back to its content before the write, and every file created
    /// is gone.
    pub restored: bool,
    /// Files that could not be restored — changed again since, or failing to write.
    pub unrestored: Vec<String>,
}

/// `transform/check`'s parameters: the plan to check, planned again from the same request, and
/// the base revisions of the plan the user saw, so a check can never describe a different plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformCheckParamsDto {
    /// The request the plan was made from.
    pub plan: TransformPlanParamsDto,
    /// Each changed document's base revision in that plan.
    pub revisions: Vec<TransformRevisionDto>,
}

/// One changed document's base revision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformRevisionDto {
    /// Project-relative path.
    pub path: String,
    /// The plan's `base-revision` for it; empty for a created file.
    pub base_revision: String,
}

/// `transform/check`'s result: syntax errors the edit would introduce, each document's planned
/// text compared with the exact base text the plan was made from. A clean check is not a claim of
/// musical equivalence — that is the plan's own verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformCheckResultDto {
    /// Per changed document; empty when `stale`.
    pub documents: Vec<TransformCheckReportDto>,
    /// The sources no longer produce the plan that was shown: preview again.
    pub stale: bool,
    /// Why no plan could be checked: the request is now refused.
    pub refusal: Option<TransformRefusalDto>,
    /// The LilyPond release the texts were parsed with.
    pub database: TransformDatabaseDto,
}

/// One document's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TransformCheckReportDto {
    /// Project-relative path.
    pub path: String,
    /// Syntax errors in the base text; `0` for a created file.
    pub errors_before: u32,
    /// Syntax errors in the planned text.
    pub errors_after: u32,
    /// The messages of errors in the planned text that were not in the base, at most twenty.
    pub introduced: Vec<String>,
}
