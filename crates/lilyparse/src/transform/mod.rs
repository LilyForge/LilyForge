// SPDX-License-Identifier: MIT OR Apache-2.0

//! Semantic source transformations (`docs/TRANSFORMATIONS.md`): one framework over parsed and
//! analysed music that plans an edit, states its assumptions, produces lossless text edits and a
//! unified diff, and then **verifies** the result by analysing the edited source again.
//!
//! # The contract every transformation keeps
//!
//! 1. It validates that the selection is a region it supports, and otherwise returns a
//!    [`Refusal`] naming why — never a best-effort regex rewrite.
//! 2. It states its [`Assumption`]s before anything is applied.
//! 3. Its edits are [`TextEdit`]s against the exact revision it planned from
//!    ([`DocumentChange::base_revision`]); applying them to anything else is refused as stale.
//! 4. Only text inside the affected region changes, plus the octave marks and durations that the
//!    change makes necessary *outside* it (a note after a transposed passage in `\relative` mode,
//!    a duration after a rescaled one) — each counted in the plan's summary.
//! 5. Where it claims to preserve meaning, [`Verification`] says whether re-analysis agrees:
//!    `Verified`, `Failed` — and a failed plan is never applied — or `Inconclusive` when part of
//!    the music could not be modelled. A clean parse or compile is not evidence of equivalence,
//!    and is never reported as such.
//!
//! # Where this sits
//!
//! Pure functions over text already in memory, like the rest of this crate: the caller reads
//! files, resolves `\include` paths and decides which documents a project owns. `lilyls` offers
//! the parameterless transformations as code actions, the bridge's `transform` domain serves the
//! IDE's dialog, and `lilyforge transform` gives every one of them a headless dry run.

pub mod catalog;
mod diff;
mod draft;
mod durations;
mod ops;
mod renotate;
mod rewrite;
mod select;
#[cfg(test)]
mod tests;
mod unit;
mod verify;

pub use unit::{
    collect_documents, collect_unit, declared_version, include_candidates, newest_embedded,
    resolve_include_path, select_database, DatabaseReport, DatabaseSelection, DatabaseSource,
    UnitSource,
};

use std::collections::BTreeMap;

use lilycore::span::{TextRange, TextSize};
use lilycore::text::TextEdit;
use serde::{Deserialize, Serialize};

use crate::builtins::BuiltinDb;
use crate::music::transpose::SpellingPolicy;

pub use diff::unified_diff;

/// One document the transformation may read or edit.
#[derive(Debug, Clone)]
pub struct TransformDocument {
    /// The caller's identity for the document — a path relative to the project, or a URI. Used
    /// in diffs, in [`DocumentChange::key`] and when resolving includes.
    pub key: String,
    /// Its current text.
    pub text: String,
    /// Whether the project owns it. Only owned documents are ever edited.
    pub project_owned: bool,
    /// Resolved `\include` statements: statement start offset → index into
    /// [`TransformInput::documents`].
    pub includes: BTreeMap<TextSize, usize>,
    /// Keys this document's `\include`s named, or would name were a file there, that did not
    /// exist when the unit was read. The unit depends on their absence: see
    /// [`TransformPlan::unit_revisions`].
    pub absent_includes: Vec<String>,
}

/// Resolves an `\include` path written in one document to the key of the document it names —
/// used for an include a transformation writes, which the caller could not have resolved up front.
pub type IncludeResolver<'a> = &'a dyn Fn(&str, &str) -> Option<String>;

/// Everything a transformation plans from.
#[derive(Clone, Copy)]
pub struct TransformInput<'a> {
    /// The documents of the compilation unit the caller could read.
    pub documents: &'a [TransformDocument],
    /// The document compilation starts from.
    pub entry: usize,
    /// The document the selection is in.
    pub document: usize,
    /// The selection, in bytes. An empty selection is a cursor.
    pub selection: TextRange,
    /// The builtin database of the release the source declares.
    pub db: &'a BuiltinDb,
    /// Resolves includes the transformation itself writes.
    pub resolve_include: IncludeResolver<'a>,
}

impl std::fmt::Debug for TransformInput<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TransformInput")
            .field("documents", &self.documents)
            .field("entry", &self.entry)
            .field("document", &self.document)
            .field("selection", &self.selection)
            .finish_non_exhaustive()
    }
}

/// Which spelling of tuplet a wrap writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum TupletForm {
    /// `\tuplet 3/2 { … }` — notes / space.
    Tuplet,
    /// `\times 2/3 { … }` — the scaling fraction.
    Times,
}

/// A scaffold [`Operation::Wrap`] puts around a selection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "scaffold",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Scaffold {
    /// `\relative <reference> { … }`, rewriting octave marks so every pitch is unchanged. The same
    /// as [`Operation::ToRelative`] on the selection.
    Relative {
        /// The reference pitch, written as LilyPond does (`c'`). `None` picks the first note's
        /// own pitch, so it needs no octave marks.
        reference: Option<String>,
    },
    /// `\transpose <from> <to> { … }` — every pitch sounds transposed.
    Transpose {
        /// The first pitch.
        from: String,
        /// The second pitch.
        to: String,
    },
    /// `\repeat <kind> <count> { … }`.
    Repeat {
        /// `volta`, `unfold`, `percent` or `tremolo`.
        kind: String,
        /// The repeat count.
        count: u32,
    },
    /// `\tag #'<name> { … }`.
    Tag {
        /// The tag symbol.
        name: String,
    },
    /// `\new Voice = "<name>" { … }`, or `\new Voice { … }` with no name.
    Voice {
        /// The voice's name.
        name: Option<String>,
    },
    /// `\new <context> = "<name>" { … }`.
    Context {
        /// The context type (`Staff`, `PianoStaff`).
        context: String,
        /// The context's name.
        name: Option<String>,
    },
}

/// A transformation and its parameters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum Operation {
    /// Transpose by the interval from one pitch to another, as `\transpose from to` would.
    Transpose {
        /// The first pitch, written as LilyPond does (`c`).
        from: String,
        /// The second pitch (`es'`).
        to: String,
    },
    /// Transpose by a named interval: `M3`, `-m2`, `P8`.
    TransposeInterval {
        /// The interval name.
        interval: String,
    },
    /// Remove a `\relative` or `\fixed` wrapper, writing absolute octave marks.
    ToAbsolute,
    /// Wrap absolute music in `\relative`, reducing octave marks.
    ToRelative {
        /// The reference pitch; `None` uses the first note's own pitch.
        reference: Option<String>,
    },
    /// Rewrite every note name of the document in another supported language, and its
    /// `\language` directive.
    ChangeLanguage {
        /// The target language, as `\language` names it.
        language: String,
    },
    /// Respell selected pitches without changing how they sound.
    Respell {
        /// The spelling policy.
        policy: SpellingPolicy,
    },
    /// Multiply every written duration in the selection by a factor.
    ScaleDurations {
        /// The factor, `2`, `1/2`, `3/2`.
        factor: String,
    },
    /// Write every duration the selection leaves out.
    MakeDurationsExplicit,
    /// Remove every duration in the selection that repeats the previous one.
    RemoveRedundantDurations,
    /// Wrap the selection in a tuplet.
    WrapTuplet {
        /// `3/2` for `\tuplet`, `2/3` for `\times`, as written.
        ratio: String,
        /// Which command to write.
        form: TupletForm,
    },
    /// Remove the tuplet at the cursor, keeping its music.
    UnwrapTuplet,
    /// Join a note tied to a note of the same pitch into one dotted note, when that is exactly
    /// its length.
    JoinTiedNotes,
    /// Split each dotted note into tied undotted notes of the same total length.
    SplitDottedNotes,
    /// Extract the selected music into a new top-level variable.
    ExtractVariable {
        /// The variable's name.
        name: String,
    },
    /// Replace the `\variable` reference at the cursor with its value.
    InlineVariable {
        /// Remove the definition too; only allowed when this was its only reference.
        remove_definition: bool,
    },
    /// Move the definition at the cursor into an included file.
    MoveDefinition {
        /// The include path to write, relative to the document (`parts/violin.ily`).
        include: String,
    },
    /// Wrap the selection in a scaffold.
    Wrap(Scaffold),
}

impl Operation {
    /// The operation's id: its serialised `operation` tag and its [`catalog::operations`] entry.
    #[must_use]
    pub const fn id(&self) -> &'static str {
        match self {
            Self::Transpose { .. } => "transpose",
            Self::TransposeInterval { .. } => "transpose-interval",
            Self::ToAbsolute => "to-absolute",
            Self::ToRelative { .. } => "to-relative",
            Self::ChangeLanguage { .. } => "change-language",
            Self::Respell { .. } => "respell",
            Self::ScaleDurations { .. } => "scale-durations",
            Self::MakeDurationsExplicit => "make-durations-explicit",
            Self::RemoveRedundantDurations => "remove-redundant-durations",
            Self::WrapTuplet { .. } => "wrap-tuplet",
            Self::UnwrapTuplet => "unwrap-tuplet",
            Self::JoinTiedNotes => "join-tied-notes",
            Self::SplitDottedNotes => "split-dotted-notes",
            Self::ExtractVariable { .. } => "extract-variable",
            Self::InlineVariable { .. } => "inline-variable",
            Self::MoveDefinition { .. } => "move-definition",
            Self::Wrap(_) => "wrap",
        }
    }
}

/// Why a transformation declined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RefusalKind {
    /// The selection is not a region this transformation supports.
    UnsupportedSyntax,
    /// The selection's meaning cannot be established: Scheme-generated music, a variable used
    /// in several contexts, unknown relative state.
    AmbiguousSemantics,
    /// A parameter is invalid.
    InvalidParameter,
    /// There is nothing for it to change.
    NothingToChange,
    /// It would edit a document the project does not own.
    NotProjectOwned,
    /// The document changed since the plan was made.
    StaleBase,
}

/// A transformation's refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Refusal {
    /// The kind.
    pub kind: RefusalKind,
    /// A stable code for localisation, `transform.refused.<reason>`.
    pub code: String,
    /// An English explanation naming what was refused.
    pub message: String,
    /// The document and range of the construct that caused it, when there is one.
    pub location: Option<Location>,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Refusal {}

/// A range in one document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Location {
    /// Index into [`TransformInput::documents`].
    pub document: usize,
    /// Byte range.
    pub range: ByteRange,
}

/// A byte range, serialisable without `lilycore`'s optional `serde` feature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByteRange {
    /// Inclusive start.
    pub start: u32,
    /// Exclusive end.
    pub end: u32,
}

impl From<TextRange> for ByteRange {
    fn from(range: TextRange) -> Self {
        Self {
            start: range.start().to_u32(),
            end: range.end().to_u32(),
        }
    }
}

/// A replacement of a byte range.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ByteEdit {
    /// The range replaced, in the base text.
    pub range: ByteRange,
    /// What replaces it.
    pub text: String,
}

impl From<&TextEdit> for ByteEdit {
    fn from(edit: &TextEdit) -> Self {
        Self {
            range: edit.range.into(),
            text: edit.new_text.clone(),
        }
    }
}

/// Something the plan relies on that analysis cannot prove.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Assumption {
    /// A stable code for localisation, `transform.assumption.<reason>`.
    pub code: String,
    /// An English statement of the assumption.
    pub message: String,
}

/// The edits to one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentChange {
    /// The document's key.
    pub key: String,
    /// The document's index, or `None` for one this change creates.
    pub document: Option<usize>,
    /// [`revision`] of the text the edits apply to; empty for a created document.
    pub base_revision: String,
    /// Edits against that text, sorted and non-overlapping. A created document has one insertion.
    pub edits: Vec<ByteEdit>,
    /// The text after the edits.
    pub new_text: String,
}

/// The identity of one document a plan was derived from: every document of the compilation unit
/// the transformation read — the changed ones and the ones only read (`\language`, the `\relative`
/// reference or inherited duration before the selection, a definition, the include order).
///
/// A plan is a contract about exactly these texts. If any of them changes, the plan's edits may
/// still apply cleanly to the changed documents while meaning something else, so a caller must
/// refuse to apply it and plan again. Distinct from [`DocumentChange::base_revision`], which names
/// only the text a change's edits apply to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitRevision {
    /// The document's key.
    pub key: String,
    /// [`revision`] of the exact text read — an editor's unsaved buffer included — or empty for a
    /// document an `\include` named, or would name, that did not exist
    /// ([`TransformDocument::absent_includes`]).
    pub revision: String,
}

/// One fact that differs between the analysis before and after a transformation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Mismatch {
    /// Which root the event belongs to, rendered.
    pub root: String,
    /// The event's position among that root's events.
    pub event: usize,
    /// What was expected.
    pub expected: String,
    /// What the edited source means.
    pub found: String,
    /// Where the event is in the edited document.
    pub location: Option<Location>,
}

/// What re-analysis said about a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
pub enum Verification {
    /// Every compared pitch, duration and moment matched the transformation's claim.
    Verified {
        /// Events compared.
        events: usize,
    },
    /// At least one did not. The plan must not be applied.
    Failed {
        /// The differences, at most a bounded number.
        mismatches: Vec<Mismatch>,
    },
    /// Nothing contradicted the claim, but not everything could be compared.
    Inconclusive {
        /// Events compared.
        events: usize,
        /// Why the rest could not be.
        reason: String,
    },
    /// The transformation deliberately changes meaning and claims no preservation.
    NotClaimed {
        /// What it changes.
        reason: String,
    },
}

/// A planned transformation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransformPlan {
    /// The operation planned.
    pub operation: Operation,
    /// A short English title.
    pub title: String,
    /// A concise semantic summary, one line per fact.
    pub summary: Vec<String>,
    /// What the plan relies on.
    pub assumptions: Vec<Assumption>,
    /// The edits, per document.
    pub changes: Vec<DocumentChange>,
    /// A unified diff of every change.
    pub diff: String,
    /// What re-analysis found.
    pub verification: Verification,
    /// Every document the plan was derived from, in unit order, then every absent include the unit
    /// depends on, with an empty revision.
    pub unit_revisions: Vec<UnitRevision>,
}

impl TransformPlan {
    /// Whether the plan may be applied: its verification did not fail.
    #[must_use]
    pub fn applicable(&self) -> bool {
        !matches!(self.verification, Verification::Failed { .. })
    }
}

/// A stable fingerprint of a text: FNV-1a over its bytes, as 16 hex digits.
#[must_use]
pub fn revision(text: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// Plan `operation` over `input`.
///
/// # Errors
///
/// A [`Refusal`] when the selection is unsupported or ambiguous, a parameter is invalid, there is
/// nothing to change, or a document to edit is not project-owned.
pub fn plan(input: TransformInput<'_>, operation: &Operation) -> Result<TransformPlan, Refusal> {
    if input.document >= input.documents.len() || input.entry >= input.documents.len() {
        return Err(refusal(
            RefusalKind::InvalidParameter,
            "document",
            "the document to transform is not part of the input",
            None,
        ));
    }
    let mut planned = ops::plan(input, operation)?;
    let mut unit_revisions: Vec<UnitRevision> = input
        .documents
        .iter()
        .map(|document| UnitRevision {
            key: document.key.clone(),
            revision: revision(&document.text),
        })
        .collect();
    for absent in input
        .documents
        .iter()
        .flat_map(|document| &document.absent_includes)
    {
        if !unit_revisions.iter().any(|known| known.key == *absent) {
            unit_revisions.push(UnitRevision {
                key: absent.clone(),
                revision: String::new(),
            });
        }
    }
    planned.unit_revisions = unit_revisions;
    Ok(planned)
}

/// Check that `plan` still applies to `current`, the texts the caller holds now, keyed like
/// [`DocumentChange::key`]: every changed document still has its base, and every document the
/// plan was derived from ([`TransformPlan::unit_revisions`]) still has the text it had.
///
/// # Errors
///
/// A [`RefusalKind::StaleBase`] refusal naming the first document that changed — code
/// `stale-base` for a document the plan edits, `stale-dependency` for one it only read — or a
/// verification-failed plan.
pub fn check_applicable(
    plan: &TransformPlan,
    current: &dyn Fn(&str) -> Option<String>,
) -> Result<(), Refusal> {
    if let Verification::Failed { .. } = plan.verification {
        return Err(refusal(
            RefusalKind::AmbiguousSemantics,
            "verification-failed",
            "re-analysis found the edit would change the music; it is not applied",
            None,
        ));
    }
    for change in &plan.changes {
        match (change.document, current(&change.key)) {
            (None, Some(_)) => {
                return Err(refusal(
                    RefusalKind::StaleBase,
                    "stale-base",
                    &format!(
                        "`{}` exists now; it did not when the transformation was planned",
                        change.key
                    ),
                    None,
                ))
            }
            (Some(_), None) => {
                return Err(refusal(
                    RefusalKind::StaleBase,
                    "stale-base",
                    &format!("`{}` can no longer be read", change.key),
                    None,
                ))
            }
            (Some(_), Some(text)) if revision(&text) != change.base_revision => {
                return Err(refusal(
                    RefusalKind::StaleBase,
                    "stale-base",
                    &format!(
                        "`{}` changed since the transformation was planned; plan it again",
                        change.key
                    ),
                    None,
                ))
            }
            _ => {}
        }
    }
    for dependency in &plan.unit_revisions {
        let now = current(&dependency.key).map_or_else(String::new, |text| revision(&text));
        if now != dependency.revision {
            return Err(refusal(
                RefusalKind::StaleBase,
                "stale-dependency",
                &format!(
                    "`{}`, which the transformation read, changed since it was planned; plan it again",
                    dependency.key
                ),
                None,
            ));
        }
    }
    Ok(())
}

pub(crate) fn refusal(
    kind: RefusalKind,
    reason: &str,
    message: &str,
    location: Option<Location>,
) -> Refusal {
    Refusal {
        kind,
        code: format!("transform.refused.{reason}"),
        message: message.to_owned(),
        location,
    }
}

pub(crate) fn assumption(reason: &str, message: &str) -> Assumption {
    Assumption {
        code: format!("transform.assumption.{reason}"),
        message: message.to_owned(),
    }
}
