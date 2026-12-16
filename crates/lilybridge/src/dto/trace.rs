// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `trace` domain: a projection of `grobtrace::provenance`/`grobtrace::override_gen` — the
//! Property Viewer's provenance chain and the Override Generator's intent/proposal/verification
//! wire shapes.
//!
//! # Every disposition is preserved, none collapsed
//!
//! [`ContributionDispositionDto`] carries every one of
//! [`grobtrace::provenance::chain::ContributionDisposition`]'s nine variants — including
//! `WrongContext`/`OutOfScope`/`Unresolved` — because `grobtrace`'s own hard rule (no explanation
//! states a cause not supported by collected data) is a UI obligation as much as a backend one:
//! collapsing a non-winning disposition into a generic "rejected" would hide exactly the "why
//! didn't this win" context a user needs.
//!
//! # `OverrideProposalDto.edits` is the only thing `applyProposal` ever reads
//!
//! `diff` is a plain string for display only — see [`OverrideProposalDto`]'s own doc.

use std::collections::BTreeMap;

use grobtrace::analysis::{AnalysisCompleteness, MissingEvidence};
use grobtrace::collision::{Collision, CollisionKind, CollisionSeverity, ContactKind, SweepAxis};
use grobtrace::diff::policy::{PolicyResult, PolicyViolation};
use grobtrace::diff::{
    Aggregate, Delta2, DiffPolicy, GeometricChangeKind, GeometryChange, GeometryDiff, MatchTier,
};
use grobtrace::explain::{
    Claim, ClaimValue, DocLink, Explanation, Remedy, RemedyAction, RemedyRisk, Subject,
};
use grobtrace::override_gen::{
    DesiredValue, EditIntent, MomentRange, OverrideForm, OverrideProposal, VerificationState,
};
use grobtrace::provenance::chain::{
    ContributionDisposition, ContributionOrigin, EvidenceRef, ObservedValue, ProvenanceChain,
    ProvenanceContribution,
};
use grobtrace::scheme::breakpoint::{BreakpointSnapshot, BreakpointSpec};
use grobtrace::scheme::value::SchemeValue;
use grobtrace::spacing::breaking::{BreakAnalysis, BreakCandidate, BreakScope};
use grobtrace::spacing::horizontal::{
    ColumnKind, ColumnSpacing, SpacingAnalysis, SpacingClassification,
};
use grobtrace::trace::{
    CallbackPurity, ObservationPhase, PartialReason, PropertyValue as TracePropertyValue,
    TraceCompleteness, TraceEvent, TraceEventKind, TraceMoment,
};
use lilycore::id::FileId;
use lilycore::vfs::VfsPath;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::{resolve_location, uri_of, LocationDto};
use crate::dto::grob::{GrobIdDto, ProbeMomentDto, RationalDto};

/// Mirrors [`ObservedValue`] — the value side of a provenance contribution, or a chain's final
/// observed value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ObservedValueDto {
    /// [`ObservedValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`ObservedValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`ObservedValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`ObservedValue::Str`].
    Str {
        /// The value.
        value: String,
    },
    /// [`ObservedValue::Pair`] — `first`/`second` are formatted for display (`{value:?}`), not a
    /// recursive DTO — see `crate::dto::grob::PropertyValueDto::Pair`'s own doc for why (display-
    /// only data, never round-tripped, and a self-referential wire schema breaks `cargo xtask
    /// gen-ts`'s TypeScript generator).
    Pair {
        /// The pair's car, formatted.
        first: String,
        /// The pair's cdr, formatted.
        second: String,
    },
    /// [`ObservedValue::Callback`].
    Callback {
        /// The callback's name, when the probe could recover one.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        name: Option<String>,
    },
    /// [`ObservedValue::Unrepresentable`].
    Unrepresentable,
}

impl From<&ObservedValue> for ObservedValueDto {
    fn from(value: &ObservedValue) -> Self {
        match value {
            ObservedValue::Bool(b) => Self::Bool { value: *b },
            ObservedValue::Number(n) => Self::Number { value: *n },
            ObservedValue::Symbol(s) => Self::Symbol { value: s.clone() },
            ObservedValue::Str(s) => Self::Str { value: s.clone() },
            ObservedValue::Pair(a, b) => Self::Pair {
                first: format!("{a:?}"),
                second: format!("{b:?}"),
            },
            ObservedValue::Callback(name) => Self::Callback { name: name.clone() },
            ObservedValue::Unrepresentable => Self::Unrepresentable,
        }
    }
}

/// Mirrors [`EvidenceRef`] — where a provenance claim can be checked again. `Source` is resolved
/// to a [`LocationDto`] eagerly (at projection time), the same way `crate::dto::diagnostic`
/// resolves every [`lilycore::span::Span`] it carries — a frontend has no
/// [`lilycore::vfs::Vfs`] of its own to resolve one later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum EvidenceRefDto {
    /// [`EvidenceRef::Source`].
    Source {
        /// Where.
        location: LocationDto,
    },
    /// [`EvidenceRef::Trace`].
    Trace {
        /// The trace record's sequence number.
        sequence: u64,
    },
    /// [`EvidenceRef::Manifest`].
    Manifest {
        /// Which manifest field.
        field: String,
    },
    /// [`EvidenceRef::Builtin`].
    Builtin {
        /// The grob type/property name in `BuiltinDb`.
        name: String,
    },
    /// [`EvidenceRef::Geometry`].
    Geometry {
        /// Which grob.
        grob: GrobIdDto,
        /// Which geometric field.
        field: String,
    },
}

impl EvidenceRefDto {
    /// Project `evidence`, resolving any [`lilycore::span::Span`] it carries against `files`.
    #[must_use]
    pub fn project(evidence: &EvidenceRef, files: &BTreeMap<FileId, VfsPath>) -> Self {
        match evidence {
            EvidenceRef::Source(span) => Self::Source {
                location: resolve_location(files, *span),
            },
            EvidenceRef::Trace { sequence } => Self::Trace {
                sequence: *sequence,
            },
            EvidenceRef::Manifest(field) => Self::Manifest {
                field: field.clone(),
            },
            EvidenceRef::Builtin(name) => Self::Builtin { name: name.clone() },
            EvidenceRef::Geometry { grob, field } => Self::Geometry {
                grob: GrobIdDto::from(grob),
                field: field.clone(),
            },
        }
    }
}

/// Mirrors [`ContributionOrigin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ContributionOriginDto {
    /// [`ContributionOrigin::BuiltinDefault`].
    BuiltinDefault,
    /// [`ContributionOrigin::Override`].
    Override,
    /// [`ContributionOrigin::Once`].
    Once,
    /// [`ContributionOrigin::Tweak`].
    Tweak,
    /// [`ContributionOrigin::Revert`].
    Revert,
    /// [`ContributionOrigin::ContextSet`].
    ContextSet,
    /// [`ContributionOrigin::GrobCreated`].
    GrobCreated,
    /// [`ContributionOrigin::EngraverAssigned`].
    EngraverAssigned,
    /// [`ContributionOrigin::PropertyObserved`].
    PropertyObserved,
}

impl From<ContributionOrigin> for ContributionOriginDto {
    fn from(origin: ContributionOrigin) -> Self {
        match origin {
            ContributionOrigin::BuiltinDefault => Self::BuiltinDefault,
            ContributionOrigin::Override => Self::Override,
            ContributionOrigin::Once => Self::Once,
            ContributionOrigin::Tweak => Self::Tweak,
            ContributionOrigin::Revert => Self::Revert,
            ContributionOrigin::ContextSet => Self::ContextSet,
            ContributionOrigin::GrobCreated => Self::GrobCreated,
            ContributionOrigin::EngraverAssigned => Self::EngraverAssigned,
            ContributionOrigin::PropertyObserved => Self::PropertyObserved,
        }
    }
}

/// Mirrors [`ContributionDisposition`] exactly — all nine variants, none collapsed. See this
/// module's own doc for why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ContributionDispositionDto {
    /// [`ContributionDisposition::Applied`] — this contribution is the chain's winner.
    Applied,
    /// [`ContributionDisposition::Superseded`].
    Superseded,
    /// [`ContributionDisposition::Reverted`].
    Reverted,
    /// [`ContributionDisposition::Expired`].
    Expired,
    /// [`ContributionDisposition::OutOfScope`].
    OutOfScope,
    /// [`ContributionDisposition::WrongContext`].
    WrongContext,
    /// [`ContributionDisposition::DifferentTarget`].
    DifferentTarget,
    /// [`ContributionDisposition::ObservedButNonCausal`].
    ObservedButNonCausal,
    /// [`ContributionDisposition::Unresolved`] — available data cannot place this candidate,
    /// never silently promoted to a winner.
    Unresolved,
}

impl From<ContributionDisposition> for ContributionDispositionDto {
    fn from(disposition: ContributionDisposition) -> Self {
        match disposition {
            ContributionDisposition::Applied => Self::Applied,
            ContributionDisposition::Superseded => Self::Superseded,
            ContributionDisposition::Reverted => Self::Reverted,
            ContributionDisposition::Expired => Self::Expired,
            ContributionDisposition::OutOfScope => Self::OutOfScope,
            ContributionDisposition::WrongContext => Self::WrongContext,
            ContributionDisposition::DifferentTarget => Self::DifferentTarget,
            ContributionDisposition::ObservedButNonCausal => Self::ObservedButNonCausal,
            ContributionDisposition::Unresolved => Self::Unresolved,
        }
    }
}

/// Mirrors [`ProvenanceContribution`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProvenanceContributionDto {
    /// What kind of source this is.
    pub origin: ContributionOriginDto,
    /// The value it would contribute, when representable.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub value: Option<ObservedValueDto>,
    /// Its static source location, when it has one — jump-to-source.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub source: Option<LocationDto>,
    /// Trace record sequence numbers confirming or describing this contribution.
    pub trace_events: Vec<u64>,
    /// Whether it won, and if not, why not.
    pub disposition: ContributionDispositionDto,
    /// Why — rendered alongside `disposition`, never omitted: a mis-scoped override carries enough
    /// context for a user to understand why it did not win.
    pub reason: String,
    /// Every piece of evidence backing `disposition`/`value`.
    pub evidence: Vec<EvidenceRefDto>,
}

impl ProvenanceContributionDto {
    /// Project `contribution`, resolving every span it carries against `files`.
    #[must_use]
    pub fn project(
        contribution: &ProvenanceContribution,
        files: &BTreeMap<FileId, VfsPath>,
    ) -> Self {
        Self {
            origin: ContributionOriginDto::from(contribution.origin),
            value: contribution.value.as_ref().map(ObservedValueDto::from),
            source: contribution
                .source_span
                .map(|span| resolve_location(files, span)),
            trace_events: contribution.trace_events.clone(),
            disposition: ContributionDispositionDto::from(contribution.disposition),
            reason: contribution.reason.clone(),
            evidence: contribution
                .evidence
                .iter()
                .map(|evidence| EvidenceRefDto::project(evidence, files))
                .collect(),
        }
    }
}

/// Mirrors [`PartialReason`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PartialReasonDto {
    /// [`PartialReason::MaxEvents`].
    MaxEvents,
    /// [`PartialReason::MaxBytes`].
    MaxBytes,
    /// [`PartialReason::Truncated`].
    Truncated,
    /// [`PartialReason::CorruptRecord`].
    CorruptRecord,
}

impl From<PartialReason> for PartialReasonDto {
    fn from(reason: PartialReason) -> Self {
        match reason {
            PartialReason::MaxEvents => Self::MaxEvents,
            PartialReason::MaxBytes => Self::MaxBytes,
            PartialReason::Truncated => Self::Truncated,
            PartialReason::CorruptRecord => Self::CorruptRecord,
        }
    }
}

/// Mirrors [`TraceCompleteness`] — rendered honestly rather than folded into a boolean: an
/// explicitly unresolved chain is shown as unresolved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CompletenessDto {
    /// [`TraceCompleteness::Complete`].
    Complete,
    /// [`TraceCompleteness::Partial`].
    Partial {
        /// Why collection stopped early.
        reason: PartialReasonDto,
    },
    /// [`TraceCompleteness::Unsupported`].
    Unsupported {
        /// The capability this probe generation cannot honestly provide.
        capability: String,
    },
    /// [`TraceCompleteness::Unavailable`].
    Unavailable {
        /// Why no trace stream was available at all.
        detail: String,
    },
}

impl From<&TraceCompleteness> for CompletenessDto {
    fn from(completeness: &TraceCompleteness) -> Self {
        match completeness {
            TraceCompleteness::Complete => Self::Complete,
            TraceCompleteness::Partial(reason) => Self::Partial {
                reason: PartialReasonDto::from(reason.clone()),
            },
            TraceCompleteness::Unsupported(capability) => Self::Unsupported {
                capability: capability.clone(),
            },
            TraceCompleteness::Unavailable(detail) => Self::Unavailable {
                detail: detail.clone(),
            },
        }
    }
}

/// Mirrors [`ProvenanceChain`] — `winner: None` crosses the wire exactly as `None`, never defaulted
/// to an index, so a Property Viewer cannot accidentally bold a guess.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProvenanceChainDto {
    /// The grob this chain is about.
    pub grob: GrobIdDto,
    /// The property path explained.
    pub property_path: Vec<String>,
    /// The final observed value, from the manifest/trace.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub observed: Option<ObservedValueDto>,
    /// Every contribution considered, default first.
    pub contributions: Vec<ProvenanceContributionDto>,
    /// Index into `contributions` that won — `None` when no candidate is uniquely supported.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub winner: Option<usize>,
    /// How complete the evidence behind this chain is.
    pub completeness: CompletenessDto,
}

impl ProvenanceChainDto {
    /// Project `chain`, resolving every span it (transitively) carries against `files`.
    #[must_use]
    pub fn project(chain: &ProvenanceChain, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            grob: GrobIdDto::from(&chain.grob),
            property_path: chain.property_path.clone(),
            observed: chain.observed.as_ref().map(ObservedValueDto::from),
            contributions: chain
                .contributions
                .iter()
                .map(|contribution| ProvenanceContributionDto::project(contribution, files))
                .collect(),
            winner: chain.winner,
            completeness: CompletenessDto::from(&chain.completeness),
        }
    }
}

/// `trace/provenance`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProvenanceParamsDto {
    /// Which build's instrumented manifest (and, when present, trace) to explain against.
    pub build: String,
    /// The source file to build the static half of the analysis from (the file the grob's
    /// creating context most likely lives in — ordinarily whichever file is focused in the
    /// editor), as a `file://` URI.
    pub source: String,
    /// The grob to explain.
    pub grob: GrobIdDto,
    /// The property path, e.g. `["color"]` or `["bound-details", "left", "text"]`.
    pub property_path: Vec<String>,
    /// Run a fresh, narrowly-filtered instrumented rebuild to collect real trace evidence for
    /// exactly this grob/property before building the chain — an explicit, user-initiated action
    /// (never automatic: `grobtrace::trace::TraceFilter`'s own design is "narrow, for one user
    /// query," and a rebuild does not fit the plain fetch's own <150ms budget). `false` (the
    /// default) keeps the cheap, manifest-only path this method always had, whose chain reports
    /// `CompletenessDto::Unavailable` for every trace-dependent contribution.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub with_trace: bool,
    /// Which entry point to recompile for the `with-trace` rebuild — same convention as
    /// `crate::dto::trace::VerifyParamsDto::entry`. Ignored when `with-trace` is `false`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The build profile for the `with-trace` rebuild — same convention as
    /// `crate::dto::trace::VerifyParamsDto::profile`. Ignored when `with-trace` is `false`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
}

/// `trace/provenance`'s response — `None` when `grob` names no grob in this build's manifest.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProvenanceResultDto {
    /// The chain, when the grob was found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub chain: Option<ProvenanceChainDto>,
    /// A statement about the **scope** this answer covers, when it is narrower or more ambiguous
    /// than "the whole compilation unit".
    ///
    /// `None` is the ordinary case: the file belongs to exactly one entry point's include closure
    /// and the whole of that closure was analysed. A value here means one of two honest admissions
    /// — no project is open, or the file is included by more than one entry point and a property
    /// may resolve differently under the others. Never a reason to withhold the answer; always a
    /// reason to show it beside the answer.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scope_note: Option<String>,
}

/// Mirrors [`DesiredValue`] — never [`ObservedValueDto`]'s shape reused: a desired value has no
/// `Callback`/`Unrepresentable` case (you cannot ask for "whatever the callback would have
/// computed"), and reusing one enum for both would let a client construct a nonsensical request
/// the type system should refuse instead.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DesiredValueDto {
    /// [`DesiredValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`DesiredValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`DesiredValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`DesiredValue::Str`].
    Str {
        /// The value.
        value: String,
    },
    /// A compound value — LilyPond's dotted-pair-shaped values (a color triple, an extent) as a
    /// flat, non-recursive list, never a recursive `Pair` DTO (a self-referential wire schema
    /// breaks `cargo xtask gen-ts`'s TypeScript generator — verified directly, see
    /// `crate::dto::grob::PropertyValueDto::Pair`'s own note on the same finding).
    /// [`resolve_desired_value`] folds it right-associatively into [`DesiredValue::Pair`]'s real
    /// nested shape: `[a, b, c]` becomes `Pair(a, Pair(b, c))` — `(a . (b . c))`, the value
    /// `#(rgb-color a b c)` or a hand-written `(a . (b . c))` would both produce; deciding the
    /// concrete *written* form is entirely `grobtrace::override_gen`'s job, this DTO only carries
    /// the value.
    List {
        /// At least one element; [`resolve_desired_value`]'s own doc covers the one- and multi-
        /// element cases.
        values: Vec<DesiredScalarDto>,
    },
}

/// The non-recursive leaf [`DesiredValueDto::List`] is built from — see that variant's own doc for
/// why this is a separate type rather than [`DesiredValueDto`] nested in itself.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum DesiredScalarDto {
    /// [`DesiredValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`DesiredValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`DesiredValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`DesiredValue::Str`].
    Str {
        /// The value.
        value: String,
    },
}

impl From<&DesiredScalarDto> for DesiredValue {
    fn from(dto: &DesiredScalarDto) -> Self {
        match dto {
            DesiredScalarDto::Bool { value } => Self::Bool(*value),
            DesiredScalarDto::Number { value } => Self::Number(*value),
            DesiredScalarDto::Symbol { value } => Self::Symbol(value.clone()),
            DesiredScalarDto::Str { value } => Self::Str(value.clone()),
        }
    }
}

/// The inverse of [`DesiredValueDto`]'s wire shape — never a `From` impl, since folding
/// [`DesiredValueDto::List`] takes a slice, not a single recursive step.
///
/// An empty `List` (never produced by a conforming frontend) degrades to `DesiredValue::Bool(false)`
/// rather than panicking, per this crate's established failure-is-data policy for a malformed
/// boundary input with no sensible sole interpretation.
#[must_use]
pub fn resolve_desired_value(dto: &DesiredValueDto) -> DesiredValue {
    match dto {
        DesiredValueDto::Bool { value } => DesiredValue::Bool(*value),
        DesiredValueDto::Number { value } => DesiredValue::Number(*value),
        DesiredValueDto::Symbol { value } => DesiredValue::Symbol(value.clone()),
        DesiredValueDto::Str { value } => DesiredValue::Str(value.clone()),
        DesiredValueDto::List { values } => fold_desired_list(values),
    }
}

fn fold_desired_list(values: &[DesiredScalarDto]) -> DesiredValue {
    match values {
        [] => DesiredValue::Bool(false),
        [only] => DesiredValue::from(only),
        [first, rest @ ..] => DesiredValue::Pair(
            Box::new(DesiredValue::from(first)),
            Box::new(fold_desired_list(rest)),
        ),
    }
}

/// Mirrors [`MomentRange`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MomentRangeDto {
    /// The range's start moment.
    pub start: ProbeMomentDto,
    /// The range's end moment.
    pub end: ProbeMomentDto,
    /// The context path the range applies within.
    pub context_path: Vec<String>,
    /// The grob ending the range, when the caller identified one explicitly.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub end_grob: Option<GrobIdDto>,
}

/// Mirrors [`EditIntent`] exactly — the UI does not infer this from the click, so this is always an
/// explicit user choice, never defaulted.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum EditIntentDto {
    /// [`EditIntent::SingleObject`].
    SingleObject,
    /// [`EditIntent::SingleMoment`].
    SingleMoment,
    /// [`EditIntent::Range`].
    Range {
        /// The range.
        range: MomentRangeDto,
    },
    /// [`EditIntent::ContextRemainder`].
    ContextRemainder,
    /// [`EditIntent::ContextDefinition`].
    ContextDefinition,
}

/// The `EditIntentDto` -> [`EditIntent`] conversion, resolving `Range`'s `end_grob` against `tree`
/// (a raw `GrobIdDto` cannot become a real `groblens::manifest::GrobId`-keyed lookup on its own —
/// this is the one place a request DTO needs the manifest to finish resolving itself, done once,
/// here, rather than by every caller).
pub fn resolve_edit_intent(dto: &EditIntentDto) -> EditIntent {
    match dto {
        EditIntentDto::SingleObject => EditIntent::SingleObject,
        EditIntentDto::SingleMoment => EditIntent::SingleMoment,
        EditIntentDto::Range { range } => EditIntent::Range(MomentRange {
            start: crate::dto::grob::to_probe_moment(&range.start),
            end: crate::dto::grob::to_probe_moment(&range.end),
            context_path: range.context_path.clone(),
            end_grob: range.end_grob.as_ref().map(crate::dto::grob::to_grob_id),
        }),
        EditIntentDto::ContextRemainder => EditIntent::ContextRemainder,
        EditIntentDto::ContextDefinition => EditIntent::ContextDefinition,
    }
}

/// The intent a user has stated for a desired change — grob, property, desired value and scope,
/// together (mirrors `grobtrace::override_gen::intent::OverrideRequest`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OverrideRequestDto {
    /// The target grob.
    pub grob: GrobIdDto,
    /// The property path.
    pub property_path: Vec<String>,
    /// The desired value.
    pub desired_value: DesiredValueDto,
    /// How far the change should reach — explicit, never inferred.
    pub intent: EditIntentDto,
    /// An optimistic-concurrency token, the same shape a caller would recognise from an HTTP
    /// `ETag`: `None` for a first, exploratory `trace/propose` call (the backend has no prior
    /// expectation to check against yet, so it trusts whatever the source currently is and reports
    /// the real revision back via [`OverrideProposalDto::source_revision`]); `Some(revision)` —
    /// that same echoed-back value — for a later `trace/propose`/`trace/verify` call confirming
    /// the same edit, so `grobtrace`'s own staleness check (`OverrideError::StaleRevision`) can
    /// actually detect an edit to the source in between. A frontend never computes this value
    /// itself (the hash algorithm is a backend implementation detail); it only ever echoes one
    /// this crate already gave it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub source_revision: Option<u64>,
}

/// Mirrors [`OverrideForm`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum OverrideFormDto {
    /// [`OverrideForm::Tweak`].
    Tweak,
    /// [`OverrideForm::OnceOverride`].
    OnceOverride,
    /// [`OverrideForm::ScopedOverride`].
    ScopedOverride,
    /// [`OverrideForm::PersistentOverride`].
    PersistentOverride,
    /// [`OverrideForm::LayoutContext`].
    LayoutContext,
}

impl From<OverrideForm> for OverrideFormDto {
    fn from(form: OverrideForm) -> Self {
        match form {
            OverrideForm::Tweak => Self::Tweak,
            OverrideForm::OnceOverride => Self::OnceOverride,
            OverrideForm::ScopedOverride => Self::ScopedOverride,
            OverrideForm::PersistentOverride => Self::PersistentOverride,
            OverrideForm::LayoutContext => Self::LayoutContext,
        }
    }
}

/// One text replacement — mirrors [`lilycore::text::TextEdit`], resolved to a UTF-16
/// [`crate::dto::diagnostic::RangeDto`] the same way every other span-carrying DTO in this crate
/// is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TextEditDto {
    /// The file this edit applies to, as a `file://` URI.
    pub uri: String,
    /// The range being replaced.
    pub range: crate::dto::diagnostic::RangeDto,
    /// The replacement text. Empty for a pure deletion.
    pub new_text: String,
}

/// Mirrors [`VerificationState`] — every case rendered, never collapsed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum VerificationStateDto {
    /// [`VerificationState::NotRun`].
    NotRun,
    /// [`VerificationState::Passed`].
    Passed,
    /// [`VerificationState::Failed`].
    Failed {
        /// Evidence for why it failed.
        evidence: Vec<EvidenceRefDto>,
    },
    /// [`VerificationState::Inconclusive`].
    Inconclusive,
    /// [`VerificationState::Unavailable`].
    Unavailable,
}

impl VerificationStateDto {
    /// Project `state`, resolving any span-carrying evidence against `files`.
    #[must_use]
    pub fn project(state: &VerificationState, files: &BTreeMap<FileId, VfsPath>) -> Self {
        match state {
            VerificationState::NotRun => Self::NotRun,
            VerificationState::Passed => Self::Passed,
            VerificationState::Failed(evidence) => Self::Failed {
                evidence: evidence
                    .iter()
                    .map(|evidence| EvidenceRefDto::project(evidence, files))
                    .collect(),
            },
            VerificationState::Inconclusive => Self::Inconclusive,
            VerificationState::Unavailable => Self::Unavailable,
        }
    }
}

/// The Override Generator's own output (ADR-0004). `diff` is a plain string for **display only** —
/// `applyProposal` (the frontend's insertion path) reads `edits` exclusively, never re-parses
/// `diff`. This is the one field on this type a caller must never treat as a second source of
/// truth.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OverrideProposalDto {
    /// The selected override mechanism.
    pub form: OverrideFormDto,
    /// Why this form was selected over the alternatives.
    pub rationale: String,
    /// The unified diff of the proposed edit, for display only — see this type's own doc.
    pub diff: String,
    /// The exact edits to apply — the single source of truth for what a confirmed insertion
    /// writes.
    pub edits: Vec<TextEditDto>,
    /// The file these edits apply to, as a `file://` URI.
    pub file: String,
    /// Grobs this proposal explicitly does not intend to affect — verification's own protected
    /// set.
    pub protected_non_targets: Vec<GrobIdDto>,
    /// Verification status, rendered honestly.
    pub verification: VerificationStateDto,
    /// The source revision this proposal was generated against — echo this back unchanged as
    /// [`OverrideRequestDto::source_revision`] on a later `trace/propose`/`trace/verify` call for
    /// the same edit (confirming a preview, or re-verifying), so `grobtrace`'s own staleness check
    /// (`OverrideError::StaleRevision`) can actually detect an edit to the source in between.
    pub source_revision: u64,
    /// Portable revision checked against the live editor buffer before applying this proposal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
}

impl OverrideProposalDto {
    /// Project `proposal`, resolving every span/file id it carries against `files`.
    /// `source_revision` is the content revision the request was generated against — see this
    /// type's own `source_revision` field doc for why it is threaded through separately rather
    /// than read off `proposal` itself (`grobtrace::override_gen::OverrideProposal` does not carry
    /// it).
    #[must_use]
    pub fn project(
        proposal: &OverrideProposal,
        files: &BTreeMap<FileId, VfsPath>,
        source_revision: u64,
        source_text: &str,
    ) -> Self {
        let uri = uri_of(files, proposal.file);
        let text = lilycore::text::Text::from_str(source_text).ok();
        Self {
            form: OverrideFormDto::from(proposal.form),
            rationale: proposal.rationale.clone(),
            diff: proposal.diff.clone(),
            edits: proposal
                .edits
                .as_slice()
                .iter()
                .map(|edit| TextEditDto {
                    uri: uri.clone(),
                    range: text
                        .as_ref()
                        .map_or(crate::dto::diagnostic::RangeDto::ZERO, |text| {
                            crate::dto::diagnostic::resolve_text_range(text, edit.range)
                        }),
                    new_text: edit.new_text.clone(),
                })
                .collect(),
            file: uri,
            protected_non_targets: proposal
                .protected_non_targets
                .iter()
                .map(GrobIdDto::from)
                .collect(),
            verification: VerificationStateDto::project(&proposal.verification, files),
            source_revision,
            base_revision: Some(lilyparse::transform::revision(source_text)),
        }
    }
}

/// `trace/propose`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProposeParamsDto {
    /// Which build's instrumented manifest to propose against (its SVG output locates the
    /// insertion point via `groblens::sourcemap::GrobSourceMap`).
    pub build: String,
    /// The source file to generate the edit against, as a `file://` URI.
    pub source: String,
    /// The intent.
    pub request: OverrideRequestDto,
}

/// `trace/propose`'s response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProposeResultDto {
    /// The proposal, when one could be generated — `None` for a refused request
    /// (`crate::envelope::BridgeError` carries the typed reason in that case instead; see
    /// `crate::handlers`'s own `trace/propose` handler doc).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub proposal: Option<OverrideProposalDto>,
    /// A statement about the **scope** this answer covers, when it is narrower or more ambiguous
    /// than "the whole compilation unit".
    ///
    /// `None` is the ordinary case: the file belongs to exactly one entry point's include closure
    /// and the whole of that closure was analysed. A value here means one of two honest admissions
    /// — no project is open, or the file is included by more than one entry point and a property
    /// may resolve differently under the others. Never a reason to withhold the answer; always a
    /// reason to show it beside the answer.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scope_note: Option<String>,
}

/// `trace/verify`'s parameters — the same request `trace/propose` took (verification re-derives
/// the proposal itself, since a proposal is cheap and deterministic to regenerate, and this way
/// the caller never has to keep one around across the two calls).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct VerifyParamsDto {
    /// Which build's instrumented manifest the proposal is against.
    pub build: String,
    /// The source file the edit applies to, as a `file://` URI.
    pub source: String,
    /// The intent.
    pub request: OverrideRequestDto,
    /// Which entry point to recompile — the same entry `build` itself used, per
    /// `crate::dto::build::BuildRunParamsDto::entry`'s own convention (`None` selects the
    /// project's default entry point).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The build profile to recompile with, per
    /// `crate::dto::build::BuildRunParamsDto::profile`'s own convention.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
}

/// `trace/verify`'s response — always the fully re-proposed, now-verified proposal (a
/// `Failed`/`Inconclusive` verification is still returned, never turned into an error, since the
/// UI's own "apply anyway" path needs the diff either way).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct VerifyResultDto {
    /// The verified proposal, when one could be generated.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub proposal: Option<OverrideProposalDto>,
}

// ---------------------------------------------------------------------------------------------
// The remaining `trace`-domain surface — collision,
// spacing/break, Scheme evaluation/breakpoints, explanation and geometric diff. Every DTO below
// mirrors a real `grobtrace` type field-for-field, exactly like the provenance/override_gen DTOs
// above it; none decides anything this crate did not already decide.
// ---------------------------------------------------------------------------------------------

/// One named evidence gap. Mirrors [`MissingEvidence`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MissingEvidenceDto {
    /// [`MissingEvidence::capability`].
    pub capability: String,
    /// [`MissingEvidence::reason`].
    pub reason: String,
}

impl From<&MissingEvidence> for MissingEvidenceDto {
    fn from(gap: &MissingEvidence) -> Self {
        Self {
            capability: gap.capability.clone(),
            reason: gap.reason.clone(),
        }
    }
}

/// Mirrors [`AnalysisCompleteness`] — a *different* type from [`CompletenessDto`]'s own
/// [`TraceCompleteness`] (see `grobtrace::analysis`'s own module doc for why the two are not the
/// same enum reused): this one states whether one *analysis result* is trustworthy, not whether one
/// trace stream was fully collected. Carried through to every panel that consumes an analysis
/// result — never summarised away at the DTO boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AnalysisCompletenessDto {
    /// [`AnalysisCompleteness::Complete`].
    Complete,
    /// [`AnalysisCompleteness::Partial`] — never empty, matching the real type's own invariant.
    Partial {
        /// Every named gap.
        gaps: Vec<MissingEvidenceDto>,
    },
    /// [`AnalysisCompleteness::Unsupported`].
    Unsupported {
        /// The capability this probe/toolchain generation cannot honestly provide.
        capability: String,
    },
    /// [`AnalysisCompleteness::Unavailable`].
    Unavailable {
        /// Why no analysis could be produced at all.
        detail: String,
    },
}

impl From<&AnalysisCompleteness> for AnalysisCompletenessDto {
    fn from(completeness: &AnalysisCompleteness) -> Self {
        match completeness {
            AnalysisCompleteness::Complete => Self::Complete,
            AnalysisCompleteness::Partial(gaps) => Self::Partial {
                gaps: gaps.iter().map(MissingEvidenceDto::from).collect(),
            },
            AnalysisCompleteness::Unsupported(capability) => Self::Unsupported {
                capability: capability.clone(),
            },
            AnalysisCompleteness::Unavailable(detail) => Self::Unavailable {
                detail: detail.clone(),
            },
        }
    }
}

/// A closed interval `[start, end]` — never a bare tuple; see [`crate::dto::grob::PointDto`]'s own
/// doc for why a tuple's JSON-Schema shape defeats `cargo xtask gen-ts`'s generator.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct IntervalDto {
    /// The interval's start.
    pub start: f64,
    /// The interval's end.
    pub end: f64,
}

impl From<(f64, f64)> for IntervalDto {
    fn from((start, end): (f64, f64)) -> Self {
        Self { start, end }
    }
}

// --- collision -----------------------------------------------------------------------

/// Mirrors [`ContactKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ContactKindDto {
    /// [`ContactKind::Collision`].
    Collision,
    /// [`ContactKind::Contact`].
    Contact,
    /// [`ContactKind::Proximity`].
    Proximity,
}

impl From<ContactKind> for ContactKindDto {
    fn from(kind: ContactKind) -> Self {
        match kind {
            ContactKind::Collision => Self::Collision,
            ContactKind::Contact => Self::Contact,
            ContactKind::Proximity => Self::Proximity,
        }
    }
}

/// Mirrors [`CollisionKind`] — `Other` preserves the underlying type pair, exactly as the real type
/// does: never a dead end for a caller wanting to know what actually collided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum CollisionKindDto {
    /// [`CollisionKind::NoteStem`].
    NoteStem,
    /// [`CollisionKind::NoteAccidental`].
    NoteAccidental,
    /// [`CollisionKind::ArticulationCurve`].
    ArticulationCurve,
    /// [`CollisionKind::TextStaff`].
    TextStaff,
    /// [`CollisionKind::LyricObject`].
    LyricObject,
    /// [`CollisionKind::DynamicObject`].
    DynamicObject,
    /// [`CollisionKind::InterStaff`].
    InterStaff,
    /// [`CollisionKind::Other`].
    Other {
        /// The first grob's type.
        left: String,
        /// The second grob's type.
        right: String,
    },
}

impl From<&CollisionKind> for CollisionKindDto {
    fn from(kind: &CollisionKind) -> Self {
        match kind {
            CollisionKind::NoteStem => Self::NoteStem,
            CollisionKind::NoteAccidental => Self::NoteAccidental,
            CollisionKind::ArticulationCurve => Self::ArticulationCurve,
            CollisionKind::TextStaff => Self::TextStaff,
            CollisionKind::LyricObject => Self::LyricObject,
            CollisionKind::DynamicObject => Self::DynamicObject,
            CollisionKind::InterStaff => Self::InterStaff,
            CollisionKind::Other { left, right } => Self::Other {
                left: left.clone(),
                right: right.clone(),
            },
        }
    }
}

/// Mirrors [`CollisionSeverity`], ordered least to most severe exactly as the real type is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum CollisionSeverityDto {
    /// [`CollisionSeverity::Info`].
    Info,
    /// [`CollisionSeverity::Low`].
    Low,
    /// [`CollisionSeverity::Medium`].
    Medium,
    /// [`CollisionSeverity::High`].
    High,
}

impl From<CollisionSeverity> for CollisionSeverityDto {
    fn from(severity: CollisionSeverity) -> Self {
        match severity {
            CollisionSeverity::Info => Self::Info,
            CollisionSeverity::Low => Self::Low,
            CollisionSeverity::Medium => Self::Medium,
            CollisionSeverity::High => Self::High,
        }
    }
}

/// One collision/contact/proximity finding. Mirrors [`Collision`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CollisionDto {
    /// [`Collision::participants`] — always exactly two entries, `[left, right]`; never a fixed
    /// Rust array on the wire (json-schema-to-typescript's array handling is more predictable for
    /// a plain, dynamically-sized list than a const-generic one this crate has not exercised
    /// through the generator before).
    pub participants: Vec<GrobIdDto>,
    /// [`Collision::contact`].
    pub contact: ContactKindDto,
    /// [`Collision::kind`].
    pub kind: CollisionKindDto,
    /// [`Collision::penetration`].
    pub penetration: f64,
    /// [`Collision::interval`].
    pub interval: IntervalDto,
    /// [`Collision::severity`].
    pub severity: CollisionSeverityDto,
    /// [`Collision::responsible`] — `None` when no property-provenance evidence distinguishes one
    /// side; rendered honestly rather than defaulting to blaming one participant.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub responsible: Option<GrobIdDto>,
    /// [`Collision::evidence`].
    pub evidence: Vec<EvidenceRefDto>,
    /// [`Collision::completeness`].
    pub completeness: AnalysisCompletenessDto,
}

impl CollisionDto {
    /// Project `collision`, resolving any span-carrying evidence against `files` (collision
    /// evidence is always [`EvidenceRef::Geometry`] today, which needs no file resolution, but
    /// this stays symmetric with every other `project` helper in this module).
    #[must_use]
    pub fn project(collision: &Collision, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            participants: collision.participants.iter().map(GrobIdDto::from).collect(),
            contact: ContactKindDto::from(collision.contact),
            kind: CollisionKindDto::from(&collision.kind),
            penetration: collision.penetration,
            interval: IntervalDto::from(collision.interval),
            severity: CollisionSeverityDto::from(collision.severity),
            responsible: collision.responsible.as_ref().map(GrobIdDto::from),
            evidence: collision
                .evidence
                .iter()
                .map(|evidence| EvidenceRefDto::project(evidence, files))
                .collect(),
            completeness: AnalysisCompletenessDto::from(&collision.completeness),
        }
    }
}

/// Mirrors [`SweepAxis`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SweepAxisDto {
    /// [`SweepAxis::Vertical`].
    Vertical,
    /// [`SweepAxis::Horizontal`].
    Horizontal,
}

impl From<SweepAxisDto> for SweepAxis {
    fn from(dto: SweepAxisDto) -> Self {
        match dto {
            SweepAxisDto::Vertical => Self::Vertical,
            SweepAxisDto::Horizontal => Self::Horizontal,
        }
    }
}

/// Mirrors [`grobtrace::collision::SeverityThresholds`] — request-side only, so a caller may
/// override the default the same way `lilyforge grob collisions` could if it exposed the flag.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SeverityThresholdsDto {
    /// In staff spaces — see the real type's own field doc.
    pub medium_penetration: f64,
    /// In staff spaces.
    pub high_penetration: f64,
    /// In staff spaces, along the sweep axis.
    pub long_interval: f64,
}

impl From<SeverityThresholdsDto> for grobtrace::collision::SeverityThresholds {
    fn from(dto: SeverityThresholdsDto) -> Self {
        Self {
            medium_penetration: groblens::geometry::StaffSpace(dto.medium_penetration),
            high_penetration: groblens::geometry::StaffSpace(dto.high_penetration),
            long_interval: dto.long_interval,
        }
    }
}

/// `trace/collisions`'s parameters — mirrors `lilyforge grob collisions`'s own flags exactly with
/// `build` standing in for that command's `--manifest`/`--svg` (the IDE already has both indexed
/// for an instrumented build).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CollisionsParamsDto {
    /// Which build's instrumented manifest to analyse.
    pub build: String,
    /// Restrict analysis to one page; every page otherwise.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub page: Option<u32>,
    /// The proximity threshold, in staff spaces. `None` selects
    /// [`grobtrace::collision::CollisionOptions::default`]'s own `0.5`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub proximity_threshold: Option<f64>,
    /// Severity thresholds. `None` selects the default.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub severity_thresholds: Option<SeverityThresholdsDto>,
    /// Which axis to sweep. `None` selects [`SweepAxis::Vertical`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub axis: Option<SweepAxisDto>,
}

/// `trace/collisions`'s response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CollisionsResultDto {
    /// Every finding, in [`grobtrace::collision::collisions`]'s own deterministic order.
    pub collisions: Vec<CollisionDto>,
}

// --- spacing and break analysis -------------------------------------------------------

/// Mirrors [`ColumnKind`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ColumnKindDto {
    /// [`ColumnKind::Musical`].
    Musical,
    /// [`ColumnKind::NonMusical`].
    NonMusical,
}

impl From<ColumnKind> for ColumnKindDto {
    fn from(kind: ColumnKind) -> Self {
        match kind {
            ColumnKind::Musical => Self::Musical,
            ColumnKind::NonMusical => Self::NonMusical,
        }
    }
}

/// Mirrors [`SpacingClassification`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum SpacingClassificationDto {
    /// [`SpacingClassification::Compressed`].
    Compressed,
    /// [`SpacingClassification::Balanced`].
    Balanced,
    /// [`SpacingClassification::Loose`].
    Loose,
    /// [`SpacingClassification::Unknown`] — never guessed from actual distance alone; see the
    /// real type's own doc.
    Unknown,
}

impl From<SpacingClassification> for SpacingClassificationDto {
    fn from(classification: SpacingClassification) -> Self {
        match classification {
            SpacingClassification::Compressed => Self::Compressed,
            SpacingClassification::Balanced => Self::Balanced,
            SpacingClassification::Loose => Self::Loose,
            SpacingClassification::Unknown => Self::Unknown,
        }
    }
}

/// Mirrors [`ColumnSpacing`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ColumnSpacingDto {
    /// [`ColumnSpacing::column`].
    pub column: GrobIdDto,
    /// [`ColumnSpacing::kind`].
    pub kind: ColumnKindDto,
    /// [`ColumnSpacing::actual_distance`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub actual_distance: Option<f64>,
    /// [`ColumnSpacing::ideal_distance`] — always `None` in this probe generation; see the real
    /// type's own module doc.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ideal_distance: Option<f64>,
    /// [`ColumnSpacing::minimum_distance`] — always `None`, same reason.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub minimum_distance: Option<f64>,
    /// [`ColumnSpacing::attached`].
    pub attached: Vec<GrobIdDto>,
}

impl From<&ColumnSpacing> for ColumnSpacingDto {
    fn from(column: &ColumnSpacing) -> Self {
        Self {
            column: GrobIdDto::from(&column.column),
            kind: ColumnKindDto::from(column.kind),
            actual_distance: column.actual_distance,
            ideal_distance: column.ideal_distance,
            minimum_distance: column.minimum_distance,
            attached: column.attached.iter().map(GrobIdDto::from).collect(),
        }
    }
}

/// Mirrors [`SpacingAnalysis`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SpacingAnalysisDto {
    /// [`SpacingAnalysis::system`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub system: Option<u32>,
    /// [`SpacingAnalysis::columns`].
    pub columns: Vec<ColumnSpacingDto>,
    /// [`SpacingAnalysis::classification`].
    pub classification: SpacingClassificationDto,
    /// [`SpacingAnalysis::completeness`].
    pub completeness: AnalysisCompletenessDto,
}

impl From<&SpacingAnalysis> for SpacingAnalysisDto {
    fn from(analysis: &SpacingAnalysis) -> Self {
        Self {
            system: analysis.system,
            columns: analysis
                .columns
                .iter()
                .map(ColumnSpacingDto::from)
                .collect(),
            classification: SpacingClassificationDto::from(analysis.classification),
            completeness: AnalysisCompletenessDto::from(&analysis.completeness),
        }
    }
}

/// `trace/spacing`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SpacingParamsDto {
    /// Which build's instrumented manifest to analyse.
    pub build: String,
    /// Restrict to one system; every system otherwise.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub system: Option<u32>,
}

/// `trace/spacing`'s response — `None` when `build` names no indexed build.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SpacingResultDto {
    /// The analysis, when the build was found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub analysis: Option<SpacingAnalysisDto>,
}

/// Mirrors [`BreakScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum BreakScopeDto {
    /// [`BreakScope::Line`].
    Line,
    /// [`BreakScope::Page`].
    Page,
}

impl From<BreakScopeDto> for BreakScope {
    fn from(dto: BreakScopeDto) -> Self {
        match dto {
            BreakScopeDto::Line => Self::Line,
            BreakScopeDto::Page => Self::Page,
        }
    }
}

impl From<BreakScope> for BreakScopeDto {
    fn from(scope: BreakScope) -> Self {
        match scope {
            BreakScope::Line => Self::Line,
            BreakScope::Page => Self::Page,
        }
    }
}

/// Mirrors [`BreakCandidate`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakCandidateDto {
    /// [`BreakCandidate::column`].
    pub column: GrobIdDto,
    /// [`BreakCandidate::permission`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub permission: Option<String>,
    /// [`BreakCandidate::penalty`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub penalty: Option<f64>,
    /// [`BreakCandidate::selected`] — scope-dependent availability; see the real type's own doc.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub selected: Option<bool>,
    /// [`BreakCandidate::evidence`].
    pub evidence: Vec<EvidenceRefDto>,
}

impl BreakCandidateDto {
    #[must_use]
    fn project(candidate: &BreakCandidate, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            column: GrobIdDto::from(&candidate.column),
            permission: candidate.permission.clone(),
            penalty: candidate.penalty,
            selected: candidate.selected,
            evidence: candidate
                .evidence
                .iter()
                .map(|evidence| EvidenceRefDto::project(evidence, files))
                .collect(),
        }
    }
}

/// Mirrors [`BreakAnalysis`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakAnalysisDto {
    /// [`BreakAnalysis::scope`].
    pub scope: BreakScopeDto,
    /// [`BreakAnalysis::algorithm`] — always `None`; not observable in this probe generation.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub algorithm: Option<String>,
    /// [`BreakAnalysis::candidates`].
    pub candidates: Vec<BreakCandidateDto>,
    /// [`BreakAnalysis::completeness`].
    pub completeness: AnalysisCompletenessDto,
}

impl BreakAnalysisDto {
    /// Project `analysis`, resolving any span-carrying evidence against `files`.
    #[must_use]
    pub fn project(analysis: &BreakAnalysis, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            scope: BreakScopeDto::from(analysis.scope),
            algorithm: analysis.algorithm.clone(),
            candidates: analysis
                .candidates
                .iter()
                .map(|candidate| BreakCandidateDto::project(candidate, files))
                .collect(),
            completeness: AnalysisCompletenessDto::from(&analysis.completeness),
        }
    }
}

/// `trace/break-analysis`'s parameters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakAnalysisParamsDto {
    /// Which build's instrumented manifest to analyse.
    pub build: String,
    /// Line or page breaking.
    pub scope: BreakScopeDto,
}

/// `trace/break-analysis`'s response — `None` when `build` names no indexed build.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakAnalysisResultDto {
    /// The analysis, when the build was found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub analysis: Option<BreakAnalysisDto>,
}

// --- Scheme evaluation and breakpoints ------------------------------------------------

/// A Scheme value one level of nesting below [`SchemeValueDto`]'s own `List`/`ImproperList` —
/// every [`SchemeValue`] variant except `List`/`ImproperList` themselves, which render *here* as
/// their own bounded display text rather than a second level of typed nesting.
///
/// # Why this exists, rather than `SchemeValueDto` nesting itself
///
/// A genuinely self-referential wire schema stack-overflows `cargo xtask gen-ts`'s generator
/// (`json-schema-to-typescript`) — verified directly for this exact type (`RangeError: Maximum
/// call stack size exceeded` in `generateSetOperation`, reproduced with a first, naively-recursive
/// `List(Vec<SchemeValueDto>)`/`ImproperList(Vec<SchemeValueDto>, Box<SchemeValueDto>)` design
/// before this one), the same landmine `ObservedValueDto::Pair`'s own doc already names for a
/// `Box<Self>` shape. `SchemeValue` is depth-bounded by construction anyway
/// ([`grobtrace::scheme::value::MAX_DEPTH`]) — the console still shows every element's own type one
/// level deep (the overwhelmingly common shape for a debugger expression's result: `(1 2 "a" #t)`,
/// a grob list, a property alist's immediate entries), and nesting beyond that renders as the same
/// bounded display text [`SchemeValueDto::Opaque`] already uses for a genuinely opaque value —
/// never a fabricated flat value, never silently dropped.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SchemeLeafDto {
    /// [`SchemeValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`SchemeValue::Integer`], formatted as decimal text — see [`SchemeValueDto`]'s own doc.
    Integer {
        /// The value.
        value: String,
    },
    /// [`SchemeValue::Rational`].
    Rational {
        /// `"numerator/denominator"`.
        value: String,
    },
    /// [`SchemeValue::Float`].
    Float {
        /// The value.
        value: f64,
    },
    /// [`SchemeValue::String`].
    String {
        /// The value.
        value: String,
    },
    /// [`SchemeValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// A nested [`SchemeValue::List`], rendered as its own bounded display text — see this type's
    /// own doc.
    List {
        /// A bounded textual display of the nested list.
        display: String,
        /// How many elements it holds.
        count: usize,
    },
    /// A nested [`SchemeValue::ImproperList`], rendered the same way.
    ImproperList {
        /// A bounded textual display of the nested improper list.
        display: String,
    },
    /// [`SchemeValue::Grob`].
    Grob {
        /// The bounded, opaque display text.
        display: String,
    },
    /// [`SchemeValue::Context`].
    Context {
        /// The chain of context names, from this context upward.
        names: Vec<String>,
    },
    /// [`SchemeValue::Opaque`].
    Opaque {
        /// The value's own type/class name.
        type_name: String,
        /// A bounded textual display.
        display: String,
    },
    /// [`SchemeValue::Truncated`].
    Truncated,
}

impl From<&SchemeValue> for SchemeLeafDto {
    fn from(value: &SchemeValue) -> Self {
        match value {
            SchemeValue::Bool(value) => Self::Bool { value: *value },
            SchemeValue::Integer(value) => Self::Integer {
                value: value.to_string(),
            },
            SchemeValue::Rational(value) => Self::Rational {
                value: value.clone(),
            },
            SchemeValue::Float(value) => Self::Float { value: *value },
            SchemeValue::String(value) => Self::String {
                value: value.clone(),
            },
            SchemeValue::Symbol(value) => Self::Symbol {
                value: value.clone(),
            },
            SchemeValue::List(items) => Self::List {
                display: format!("{value:?}"),
                count: items.len(),
            },
            SchemeValue::ImproperList(..) => Self::ImproperList {
                display: format!("{value:?}"),
            },
            SchemeValue::Grob(display) => Self::Grob {
                display: display.clone(),
            },
            SchemeValue::Context(names) => Self::Context {
                names: names.clone(),
            },
            SchemeValue::Opaque { type_name, display } => Self::Opaque {
                type_name: type_name.clone(),
                display: display.clone(),
            },
            SchemeValue::Truncated => Self::Truncated,
        }
    }
}

/// Mirrors [`SchemeValue`] exactly — every variant this evaluator can produce, none collapsed to a
/// string that looks like a real one. `Integer` and `Rational` both cross the wire as text, never a
/// JSON number: [`SchemeValue::Integer`] is an `i128`, outside JSON's safe-integer range for a
/// JavaScript client, and [`SchemeValue::Rational`] is already a string on the Rust side (see that
/// variant's own doc). `List`/`ImproperList`'s own elements are [`SchemeLeafDto`], not `Self` — see
/// that type's own doc for why a genuinely self-referential shape here is not safe to generate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SchemeValueDto {
    /// [`SchemeValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`SchemeValue::Integer`], formatted as decimal text — see this type's own doc.
    Integer {
        /// The value.
        value: String,
    },
    /// [`SchemeValue::Rational`].
    Rational {
        /// `"numerator/denominator"`.
        value: String,
    },
    /// [`SchemeValue::Float`].
    Float {
        /// The value.
        value: f64,
    },
    /// [`SchemeValue::String`].
    String {
        /// The value.
        value: String,
    },
    /// [`SchemeValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`SchemeValue::List`].
    List {
        /// The elements, in order, one level deep.
        values: Vec<SchemeLeafDto>,
    },
    /// [`SchemeValue::ImproperList`].
    ImproperList {
        /// The proper prefix, one level deep.
        values: Vec<SchemeLeafDto>,
        /// The final, non-list `cdr`.
        tail: SchemeLeafDto,
    },
    /// [`SchemeValue::Grob`].
    Grob {
        /// The bounded, opaque display text.
        display: String,
    },
    /// [`SchemeValue::Context`].
    Context {
        /// The chain of context names, from this context upward.
        names: Vec<String>,
    },
    /// [`SchemeValue::Opaque`].
    Opaque {
        /// The value's own type/class name.
        type_name: String,
        /// A bounded textual display.
        display: String,
    },
    /// [`SchemeValue::Truncated`].
    Truncated,
}

impl From<&SchemeValue> for SchemeValueDto {
    fn from(value: &SchemeValue) -> Self {
        match value {
            SchemeValue::Bool(value) => Self::Bool { value: *value },
            SchemeValue::Integer(value) => Self::Integer {
                value: value.to_string(),
            },
            SchemeValue::Rational(value) => Self::Rational {
                value: value.clone(),
            },
            SchemeValue::Float(value) => Self::Float { value: *value },
            SchemeValue::String(value) => Self::String {
                value: value.clone(),
            },
            SchemeValue::Symbol(value) => Self::Symbol {
                value: value.clone(),
            },
            SchemeValue::List(items) => Self::List {
                values: items.iter().map(SchemeLeafDto::from).collect(),
            },
            SchemeValue::ImproperList(items, tail) => Self::ImproperList {
                values: items.iter().map(SchemeLeafDto::from).collect(),
                tail: SchemeLeafDto::from(tail.as_ref()),
            },
            SchemeValue::Grob(display) => Self::Grob {
                display: display.clone(),
            },
            SchemeValue::Context(names) => Self::Context {
                names: names.clone(),
            },
            SchemeValue::Opaque { type_name, display } => Self::Opaque {
                type_name: type_name.clone(),
                display: display.clone(),
            },
            SchemeValue::Truncated => Self::Truncated,
        }
    }
}

/// `trace/eval`'s parameters. `build`/`entry`/`profile` select the toolchain/project a dedicated
/// process is spawned from, the same convention [`VerifyParamsDto`] uses; evaluation itself always
/// runs in a bare top-level context (`grobtrace::scheme::request::EvalContext::bare`), matching
/// `lilyforge grob eval`'s own current behaviour — never `\include`d against a live score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SchemeEvalParamsDto {
    /// The Scheme expression to evaluate — never parsed or inspected by this crate.
    pub expression: String,
    /// Which entry point selects the toolchain/project to evaluate against. `None` selects the
    /// project's default entry point.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The build profile, same convention as [`VerifyParamsDto::profile`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
    /// The wall-clock timeout, in seconds. `None` selects
    /// [`grobtrace::scheme::request::SchemeRequest::new`]'s own default (10s).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub timeout_secs: Option<u64>,
    /// Confirm evaluation despite the project not being marked trusted — the Scheme console's own
    /// `TrustConfirmation` flow, the same boolean convention
    /// [`crate::dto::build::BuildRunParamsDto::trust`] already uses.
    #[serde(default)]
    pub trust: bool,
}

/// `trace/eval`'s response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SchemeEvalResultDto {
    /// [`grobtrace::scheme::process::SchemeResult::value`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub value: Option<SchemeValueDto>,
    /// Standard output the dedicated process produced.
    pub stdout: String,
    /// Standard error the dedicated process produced.
    pub stderr: String,
    /// Diagnostics parsed from the process's output.
    pub diagnostics: Vec<crate::dto::diagnostic::DiagnosticDto>,
    /// How long the process ran, in milliseconds.
    pub duration_ms: u64,
    /// Whether a value was actually obtained, and if not, why.
    pub completeness: AnalysisCompletenessDto,
}

/// Mirrors [`ObservationPhase`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ObservationPhaseDto {
    /// [`ObservationPhase::Resolved`].
    Resolved,
    /// [`ObservationPhase::Unresolved`].
    Unresolved,
}

impl From<ObservationPhase> for ObservationPhaseDto {
    fn from(phase: ObservationPhase) -> Self {
        match phase {
            ObservationPhase::Resolved => Self::Resolved,
            ObservationPhase::Unresolved => Self::Unresolved,
        }
    }
}

/// Mirrors [`CallbackPurity`] — kept, though this collector never constructs a
/// `CallbackEntered`/`CallbackReturned` event today, because the API is normative in capability;
/// see [`TraceEventKindDto::CallbackEntered`]'s own doc.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum CallbackPurityDto {
    /// [`CallbackPurity::Pure`].
    Pure,
    /// [`CallbackPurity::Unpure`].
    Unpure,
}

impl From<CallbackPurity> for CallbackPurityDto {
    fn from(purity: CallbackPurity) -> Self {
        match purity {
            CallbackPurity::Pure => Self::Pure,
            CallbackPurity::Unpure => Self::Unpure,
        }
    }
}

/// Mirrors [`TracePropertyValue`] (`grobtrace::trace::PropertyValue`) — **not**
/// [`crate::dto::grob::PropertyValueDto`], which mirrors the unrelated
/// `groblens::manifest::PropertyValue` and carries a `Callback` variant this type does not have.
/// `Pair`'s two sides are formatted for display, not a recursive DTO — the same established
/// convention [`ObservedValueDto::Pair`] already uses, for the same reason (never round-tripped,
/// no benefit from paying a self-referential wire schema's cost).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TracePropertyValueDto {
    /// [`TracePropertyValue::Bool`].
    Bool {
        /// The value.
        value: bool,
    },
    /// [`TracePropertyValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`TracePropertyValue::Symbol`].
    Symbol {
        /// The value.
        value: String,
    },
    /// [`TracePropertyValue::Str`].
    Str {
        /// The value.
        value: String,
    },
    /// [`TracePropertyValue::Pair`] — formatted for display; see this type's own doc.
    Pair {
        /// The pair's car, formatted.
        first: String,
        /// The pair's cdr, formatted.
        second: String,
    },
    /// [`TracePropertyValue::Unrepresentable`].
    Unrepresentable,
}

impl From<&TracePropertyValue> for TracePropertyValueDto {
    fn from(value: &TracePropertyValue) -> Self {
        match value {
            TracePropertyValue::Bool(value) => Self::Bool { value: *value },
            TracePropertyValue::Number(value) => Self::Number { value: *value },
            TracePropertyValue::Symbol(value) => Self::Symbol {
                value: value.clone(),
            },
            TracePropertyValue::Str(value) => Self::Str {
                value: value.clone(),
            },
            TracePropertyValue::Pair(first, second) => Self::Pair {
                first: format!("{first:?}"),
                second: format!("{second:?}"),
            },
            TracePropertyValue::Unrepresentable => Self::Unrepresentable,
        }
    }
}

/// Mirrors [`TraceMoment`] — distinct from [`ProbeMomentDto`] on the wire for the same reason the
/// two Rust types stay distinct (`grobtrace::trace`'s own module doc).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TraceMomentDto {
    /// [`TraceMoment::main`].
    pub main: RationalDto,
    /// [`TraceMoment::grace`].
    pub grace: RationalDto,
}

impl From<&TraceMoment> for TraceMomentDto {
    fn from(moment: &TraceMoment) -> Self {
        Self {
            main: RationalDto::from(moment.main),
            grace: RationalDto::from(moment.grace),
        }
    }
}

/// Mirrors [`TraceEventKind`] — every variant, including the two this collector never
/// constructs ([`TraceEventKind::CallbackEntered`]/[`TraceEventKind::CallbackReturned`]), since the
/// API is normative in capability; see `grobtrace::trace::format`'s own module doc.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum TraceEventKindDto {
    /// [`TraceEventKind::GrobCreated`].
    GrobCreated {
        /// The grob's type name.
        grob_type: String,
    },
    /// [`TraceEventKind::PropertyObserved`].
    PropertyObserved {
        /// The grob's type name.
        grob_type: String,
        /// The property observed.
        property: String,
        /// The value, when [`ObservationPhaseDto::Resolved`].
        #[serde(skip_serializing_if = "Option::is_none", default)]
        value: Option<TracePropertyValueDto>,
        /// Which phase.
        phase: ObservationPhaseDto,
    },
    /// [`TraceEventKind::CallbackEntered`] — never constructed by this probe generation.
    CallbackEntered {
        /// The callback's name, when known.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        name: Option<String>,
        /// Which calling convention.
        purity: CallbackPurityDto,
    },
    /// [`TraceEventKind::CallbackReturned`] — never constructed by this probe generation.
    CallbackReturned {
        /// The callback's name, when known.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        name: Option<String>,
        /// The value it returned.
        value: TracePropertyValueDto,
        /// Which calling convention.
        purity: CallbackPurityDto,
    },
    /// [`TraceEventKind::EngraverAssigned`].
    EngraverAssigned {
        /// The grob's type name.
        grob_type: String,
        /// The engraver's class name.
        engraver: String,
    },
}

impl From<&TraceEventKind> for TraceEventKindDto {
    fn from(kind: &TraceEventKind) -> Self {
        match kind {
            TraceEventKind::GrobCreated { grob_type } => Self::GrobCreated {
                grob_type: grob_type.clone(),
            },
            TraceEventKind::PropertyObserved {
                grob_type,
                property,
                value,
                phase,
            } => Self::PropertyObserved {
                grob_type: grob_type.clone(),
                property: property.clone(),
                value: value.as_ref().map(TracePropertyValueDto::from),
                phase: ObservationPhaseDto::from(*phase),
            },
            TraceEventKind::CallbackEntered { name, purity } => Self::CallbackEntered {
                name: name.clone(),
                purity: CallbackPurityDto::from(*purity),
            },
            TraceEventKind::CallbackReturned {
                name,
                value,
                purity,
            } => Self::CallbackReturned {
                name: name.clone(),
                value: TracePropertyValueDto::from(value),
                purity: CallbackPurityDto::from(*purity),
            },
            TraceEventKind::EngraverAssigned {
                grob_type,
                engraver,
            } => Self::EngraverAssigned {
                grob_type: grob_type.clone(),
                engraver: engraver.clone(),
            },
        }
    }
}

/// One trace record, minus its build identity — this session's own bridge state already scopes
/// every query to one build, so `TraceEvent::build_id`/`evidence.build_id` would be redundant on
/// every wire value. Mirrors [`TraceEvent`] otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TraceEventDto {
    /// [`TraceEvent::sequence`] — what [`EvidenceRefDto::Trace`] cites.
    pub sequence: u64,
    /// [`TraceEvent::context_path`].
    pub context_path: Vec<String>,
    /// [`TraceEvent::moment`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub moment: Option<TraceMomentDto>,
    /// [`TraceEvent::ordinal`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub ordinal: Option<u32>,
    /// [`TraceEvent::piece`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub piece: Option<u32>,
    /// [`TraceEvent::kind`].
    pub kind: TraceEventKindDto,
}

impl From<&TraceEvent> for TraceEventDto {
    fn from(event: &TraceEvent) -> Self {
        Self {
            sequence: event.sequence,
            context_path: event.context_path.clone(),
            moment: event.moment.as_ref().map(TraceMomentDto::from),
            ordinal: event.ordinal,
            piece: event.piece,
            kind: TraceEventKindDto::from(&event.kind),
        }
    }
}

/// Mirrors [`BreakpointSpec`] — a filter over an already-collected trace, never a live pause; see
/// that type's own module doc, which this DTO's every consumer must keep visible in the UI
/// (explicitly, and never presented otherwise).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakpointSpecDto {
    /// [`BreakpointSpec::grob_type`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub grob_type: Option<String>,
    /// [`BreakpointSpec::property`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub property: Option<String>,
    /// [`BreakpointSpec::context_prefix`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub context_prefix: Option<Vec<String>>,
    /// [`BreakpointSpec::hit_count`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub hit_count: Option<u32>,
}

/// The inverse of [`BreakpointSpecDto`] — a request DTO becomes a real [`BreakpointSpec`] this
/// way, once, at the boundary, matching [`resolve_edit_intent`]'s own established convention.
#[must_use]
pub fn resolve_breakpoint_spec(dto: &BreakpointSpecDto) -> BreakpointSpec {
    BreakpointSpec {
        grob_type: dto.grob_type.clone(),
        property: dto.property.clone(),
        context_prefix: dto.context_prefix.clone(),
        hit_count: dto.hit_count,
    }
}

/// Mirrors [`BreakpointSnapshot`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakpointSnapshotDto {
    /// [`BreakpointSnapshot::grob`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub grob: Option<GrobIdDto>,
    /// [`BreakpointSnapshot::event`].
    pub event: TraceEventDto,
    /// [`BreakpointSnapshot::hit_number`].
    pub hit_number: u32,
    /// [`BreakpointSnapshot::completeness`] — always
    /// [`AnalysisCompletenessDto::Unsupported`]`{ capability: "callback-entry" }`; see
    /// [`BreakpointSpecDto`]'s own doc.
    pub completeness: AnalysisCompletenessDto,
}

impl From<&BreakpointSnapshot> for BreakpointSnapshotDto {
    fn from(snapshot: &BreakpointSnapshot) -> Self {
        Self {
            grob: snapshot.grob.as_ref().map(GrobIdDto::from),
            event: TraceEventDto::from(&snapshot.event),
            hit_number: snapshot.hit_number,
            completeness: AnalysisCompletenessDto::from(&snapshot.completeness),
        }
    }
}

/// `trace/breakpoints`'s parameters: run a fresh, narrowly-filtered debug rebuild (never the user's
/// own build) and evaluate `spec` against the trace it collects — the dedicated-debug-run scoping
/// breakpoints always have.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakpointsParamsDto {
    /// Which entry point to rebuild, same convention as [`SchemeEvalParamsDto::entry`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The build profile, same convention as [`SchemeEvalParamsDto::profile`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
    /// The breakpoint filter.
    pub spec: BreakpointSpecDto,
}

/// `trace/breakpoints`'s response.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BreakpointsResultDto {
    /// Every match, in the order the trace was collected.
    pub snapshots: Vec<BreakpointSnapshotDto>,
    /// The rebuild's own trace-*collection* completeness — [`CompletenessDto`] (mirrors
    /// [`TraceCompleteness`]), not [`AnalysisCompletenessDto`]: this is whether the trace stream
    /// itself was fully collected, distinct from any one snapshot's own always-`Unsupported`
    /// [`AnalysisCompletenessDto`] for the `"callback-entry"` capability (see
    /// [`BreakpointSnapshotDto::completeness`]'s own doc, and `grobtrace::analysis`'s own module
    /// doc for why the two enums are never conflated).
    pub completeness: CompletenessDto,
}

/// One row of `docs/SCHEME-DEBUGGER.md` §6's isolation matrix — reproduced verbatim by
/// [`platform_capability`], never hand-copied into the frontend as static text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct IsolationMechanismDto {
    /// The mechanism's name, e.g. `"Process isolation"`.
    pub mechanism: String,
    /// What it stops.
    pub stops: String,
    /// Which platforms it is enforced on.
    pub enforced_on: String,
    /// Whether this is a real boundary — `docs/SCHEME-DEBUGGER.md` §6's own "Real boundary?"
    /// column, verbatim.
    pub real_boundary: bool,
    /// The honest caveat when `real_boundary` is `false`, or `None` when it is `true`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub caveat: Option<String>,
}

/// `trace/platform-capability`'s response: the actual, platform-reported capability set this
/// running process can measure — `docs/SCHEME-DEBUGGER.md` §6's table, projected fresh on every
/// call rather than baked into the frontend once — never a paraphrase that sounds more reassuring.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlatformCapabilityDto {
    /// This process's own operating system, per [`std::env::consts::OS`] — `"linux"`, `"macos"`,
    /// `"windows"`, or whatever else Rust itself reports.
    pub os: String,
    /// Every mechanism, in `docs/SCHEME-DEBUGGER.md` §6's own order.
    pub mechanisms: Vec<IsolationMechanismDto>,
    /// The closing summary sentence from `docs/SCHEME-DEBUGGER.md` §6, verbatim.
    pub summary: String,
}

/// `trace/platform-capability`'s response: `docs/SCHEME-DEBUGGER.md` §6's own isolation matrix,
/// centrally sourced from this one function rather than duplicated as frontend prose — the single
/// place that table's content is allowed to live — never a paraphrase that sounds more reassuring.
/// Callers fetch this fresh every session; nothing about it is cached across a process restart, so
/// an OS-specific fix only ever needs to change this one function.
#[must_use]
pub fn platform_capability() -> PlatformCapabilityDto {
    PlatformCapabilityDto {
        os: std::env::consts::OS.to_owned(),
        mechanisms: vec![
            IsolationMechanismDto {
                mechanism: "Process isolation".to_owned(),
                stops: "A crash or malicious Scheme corrupting LilyForge itself".to_owned(),
                enforced_on: "Linux, macOS, Windows".to_owned(),
                real_boundary: true,
                caveat: None,
            },
            IsolationMechanismDto {
                mechanism: "Trust policy".to_owned(),
                stops: "An accidental evaluation against an unreviewed score".to_owned(),
                enforced_on: "All (a policy, not an OS mechanism)".to_owned(),
                real_boundary: false,
                caveat: Some("a confirmation, not a technical barrier".to_owned()),
            },
            IsolationMechanismDto {
                mechanism: "Working-directory confinement".to_owned(),
                stops: "A stray relative-path write landing outside the scratch directory"
                    .to_owned(),
                enforced_on: "Linux, macOS, Windows".to_owned(),
                real_boundary: false,
                caveat: Some("trivially bypassed by an absolute path".to_owned()),
            },
            IsolationMechanismDto {
                mechanism: "Wall-clock timeout".to_owned(),
                stops: "An infinite loop consuming the machine forever".to_owned(),
                enforced_on: "Linux, macOS, Windows".to_owned(),
                real_boundary: false,
                caveat: Some("bounds duration, not what happens during it".to_owned()),
            },
            IsolationMechanismDto {
                mechanism: "Memory ceiling".to_owned(),
                stops: "Memory exhaustion".to_owned(),
                enforced_on: "Nowhere — aspirational only".to_owned(),
                real_boundary: false,
                caveat: None,
            },
            IsolationMechanismDto {
                mechanism: "Bounded value printer".to_owned(),
                stops: "Unbounded/cyclic result serialisation".to_owned(),
                enforced_on: "Inside the Guile process, before any output is written".to_owned(),
                real_boundary: true,
                caveat: Some(
                    "for the printer itself — not a claim about the evaluation's own effects"
                        .to_owned(),
                ),
            },
        ],
        summary: "the process boundary is real, and everything else on this page is a speed \
                  bump for a lazy mistake, not a wall against a determined attacker"
            .to_owned(),
    }
}

// --- explanation -----------------------------------------------------------------------

/// Mirrors [`Subject`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum SubjectDto {
    /// [`Subject::Grob`].
    Grob {
        /// The grob.
        grob: GrobIdDto,
    },
    /// [`Subject::Pair`].
    Pair {
        /// The first grob.
        left: GrobIdDto,
        /// The second grob.
        right: GrobIdDto,
    },
    /// [`Subject::Build`].
    Build,
}

impl From<&Subject> for SubjectDto {
    fn from(subject: &Subject) -> Self {
        match subject {
            Subject::Grob(grob) => Self::Grob {
                grob: GrobIdDto::from(grob),
            },
            Subject::Pair(left, right) => Self::Pair {
                left: GrobIdDto::from(left),
                right: GrobIdDto::from(right),
            },
            Subject::Build => Self::Build,
        }
    }
}

/// Mirrors [`ClaimValue`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum ClaimValueDto {
    /// [`ClaimValue::Tag`].
    Tag {
        /// The tag.
        value: String,
    },
    /// [`ClaimValue::Number`].
    Number {
        /// The value.
        value: f64,
    },
    /// [`ClaimValue::Grob`].
    Grob {
        /// The grob.
        value: GrobIdDto,
    },
    /// [`ClaimValue::Text`].
    Text {
        /// The text — informational only, never parsed for meaning; see the real type's own doc.
        value: String,
    },
}

impl From<&ClaimValue> for ClaimValueDto {
    fn from(value: &ClaimValue) -> Self {
        match value {
            ClaimValue::Tag(value) => Self::Tag {
                value: value.clone(),
            },
            ClaimValue::Number(value) => Self::Number { value: *value },
            ClaimValue::Grob(grob) => Self::Grob {
                value: GrobIdDto::from(grob),
            },
            ClaimValue::Text(value) => Self::Text {
                value: value.clone(),
            },
        }
    }
}

/// Mirrors [`Claim`] — `rule_id` is a plain string (mirroring [`grobtrace::explain::RuleId`]'s own
/// `&'static str` payload), a link into `docs/EXPLANATIONS.md`'s rule catalogue table for the
/// explanation display to resolve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ClaimDto {
    /// [`Claim::rule_id`], as text.
    pub rule_id: String,
    /// [`Claim::subject`].
    pub subject: SubjectDto,
    /// [`Claim::predicate`].
    pub predicate: String,
    /// [`Claim::object`].
    pub object: ClaimValueDto,
    /// [`Claim::evidence`] — never empty, matching the real type's own construction guarantee.
    pub evidence: Vec<EvidenceRefDto>,
}

impl ClaimDto {
    #[must_use]
    fn project(claim: &Claim, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            rule_id: claim.rule_id.0.to_owned(),
            subject: SubjectDto::from(&claim.subject),
            predicate: claim.predicate.to_owned(),
            object: ClaimValueDto::from(&claim.object),
            evidence: claim
                .evidence
                .iter()
                .map(|evidence| EvidenceRefDto::project(evidence, files))
                .collect(),
        }
    }
}

/// Mirrors [`RemedyAction`] — never source code: the explanation engine never emits source code
/// directly (the Override Generator, `crate::dto::trace::OverrideProposalDto`, is the one place
/// that happens, only on explicit request).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RemedyActionDto {
    /// [`RemedyAction::InspectExistingOverride`].
    InspectExistingOverride,
    /// [`RemedyAction::AdjustProperty`].
    AdjustProperty {
        /// The property.
        property: String,
    },
    /// [`RemedyAction::ChangeBreakPermission`].
    ChangeBreakPermission,
    /// [`RemedyAction::RequestOverrideProposal`].
    RequestOverrideProposal {
        /// The property an Override Generator request should target.
        property: String,
    },
}

impl From<&RemedyAction> for RemedyActionDto {
    fn from(action: &RemedyAction) -> Self {
        match action {
            RemedyAction::InspectExistingOverride => Self::InspectExistingOverride,
            RemedyAction::AdjustProperty { property } => Self::AdjustProperty {
                property: property.clone(),
            },
            RemedyAction::ChangeBreakPermission => Self::ChangeBreakPermission,
            RemedyAction::RequestOverrideProposal { property } => Self::RequestOverrideProposal {
                property: property.clone(),
            },
        }
    }
}

/// Mirrors [`RemedyRisk`], ordered least to most broad/risky, exactly as the real type is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum RemedyRiskDto {
    /// [`RemedyRisk::Low`].
    Low,
    /// [`RemedyRisk::Medium`].
    Medium,
    /// [`RemedyRisk::High`].
    High,
}

impl From<RemedyRisk> for RemedyRiskDto {
    fn from(risk: RemedyRisk) -> Self {
        match risk {
            RemedyRisk::Low => Self::Low,
            RemedyRisk::Medium => Self::Medium,
            RemedyRisk::High => Self::High,
        }
    }
}

/// Mirrors [`DocLink`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DocLinkDto {
    /// [`DocLink::lilypond_line`].
    pub lilypond_line: String,
    /// [`DocLink::url`].
    pub url: String,
}

impl From<&DocLink> for DocLinkDto {
    fn from(link: &DocLink) -> Self {
        Self {
            lilypond_line: link.lilypond_line.clone(),
            url: link.url.clone(),
        }
    }
}

/// Mirrors [`Remedy`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RemedyDto {
    /// [`Remedy::condition`].
    pub condition: String,
    /// [`Remedy::action`].
    pub action: RemedyActionDto,
    /// [`Remedy::risk`].
    pub risk: RemedyRiskDto,
    /// [`Remedy::documentation`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub documentation: Option<DocLinkDto>,
}

impl From<&Remedy> for RemedyDto {
    fn from(remedy: &Remedy) -> Self {
        Self {
            condition: remedy.condition.clone(),
            action: RemedyActionDto::from(&remedy.action),
            risk: RemedyRiskDto::from(remedy.risk),
            documentation: remedy.documentation.as_ref().map(DocLinkDto::from),
        }
    }
}

/// Mirrors [`Explanation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ExplanationDto {
    /// [`Explanation::claims`].
    pub claims: Vec<ClaimDto>,
    /// [`Explanation::remedies`].
    pub remedies: Vec<RemedyDto>,
    /// [`Explanation::completeness`].
    pub completeness: AnalysisCompletenessDto,
    /// [`Explanation::documentation`].
    pub documentation: Vec<DocLinkDto>,
    /// [`Explanation::narrative`].
    pub narrative: String,
}

impl ExplanationDto {
    /// Project `explanation`, resolving any span-carrying evidence against `files`.
    #[must_use]
    pub fn project(explanation: &Explanation, files: &BTreeMap<FileId, VfsPath>) -> Self {
        Self {
            claims: explanation
                .claims
                .iter()
                .map(|claim| ClaimDto::project(claim, files))
                .collect(),
            remedies: explanation.remedies.iter().map(RemedyDto::from).collect(),
            completeness: AnalysisCompletenessDto::from(&explanation.completeness),
            documentation: explanation
                .documentation
                .iter()
                .map(DocLinkDto::from)
                .collect(),
            narrative: explanation.narrative.clone(),
        }
    }
}

/// `trace/explain`'s parameters: runs [`grobtrace::collision::collisions`] over `build`, then
/// [`grobtrace::explain::explain`] over the result — the same composition `lilyforge grob explain`
/// performs, mirrored exactly (the CLI and the IDE agree). Provenance-derived responsibility claims
/// are not made here (this handler passes an empty provenance slice, per
/// [`grobtrace::explain::ExplanationInput::provenance`]'s own doc — an honest, disclosed scope
/// reduction, not a silent omission).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ExplainParamsDto {
    /// Which build's instrumented manifest to explain.
    pub build: String,
    /// Restrict the underlying collision analysis to one page.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub page: Option<u32>,
    /// The proximity threshold, same convention as [`CollisionsParamsDto::proximity_threshold`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub proximity_threshold: Option<f64>,
    /// A second, already-indexed build to diff against — when set, the explanation also covers
    /// `grobtrace::diff::diff(build, compare_with)`'s own findings (the before/after mode, and the
    /// "why did this change" explanation).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub compare_with: Option<String>,
}

/// `trace/explain`'s response — `None` when `build` names no indexed build.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ExplainResultDto {
    /// The explanation, when the build was found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub explanation: Option<ExplanationDto>,
}

// --- geometric diff ---------------------------------------------------------------

/// Mirrors [`Delta2`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct Delta2Dto {
    /// [`Delta2::dx`].
    pub dx: f64,
    /// [`Delta2::dy`].
    pub dy: f64,
}

impl From<Delta2> for Delta2Dto {
    fn from(delta: Delta2) -> Self {
        Self {
            dx: delta.dx,
            dy: delta.dy,
        }
    }
}

/// Mirrors [`MatchTier`], most to least confident, exactly as the real type is.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum MatchTierDto {
    /// [`MatchTier::Exact`].
    Exact,
    /// [`MatchTier::Logical`].
    Logical,
    /// [`MatchTier::TypeContextMoment`].
    TypeContextMoment,
    /// [`MatchTier::Structural`].
    Structural,
}

impl From<MatchTier> for MatchTierDto {
    fn from(tier: MatchTier) -> Self {
        match tier {
            MatchTier::Exact => Self::Exact,
            MatchTier::Logical => Self::Logical,
            MatchTier::TypeContextMoment => Self::TypeContextMoment,
            MatchTier::Structural => Self::Structural,
        }
    }
}

/// Mirrors [`GeometricChangeKind`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GeometricChangeKindDto {
    /// [`GeometricChangeKind::Added`].
    Added,
    /// [`GeometricChangeKind::Removed`].
    Removed,
    /// [`GeometricChangeKind::Moved`].
    Moved {
        /// The displacement.
        delta: Delta2Dto,
    },
    /// [`GeometricChangeKind::ExtentChanged`].
    ExtentChanged,
    /// [`GeometricChangeKind::SkylineChanged`].
    SkylineChanged,
    /// [`GeometricChangeKind::Reparented`].
    Reparented,
    /// [`GeometricChangeKind::SystemChanged`].
    SystemChanged,
    /// [`GeometricChangeKind::PageChanged`].
    PageChanged,
    /// [`GeometricChangeKind::BreakChanged`].
    BreakChanged {
        /// Pieces before.
        before_pieces: usize,
        /// Pieces after.
        after_pieces: usize,
    },
    /// [`GeometricChangeKind::UnmatchedAmbiguous`].
    UnmatchedAmbiguous {
        /// Whether the enclosing change's grob is the `before`-side or `after`-side member.
        before_side: bool,
        /// Every equally-plausible candidate.
        candidates: Vec<GrobIdDto>,
    },
}

impl From<&GeometricChangeKind> for GeometricChangeKindDto {
    fn from(kind: &GeometricChangeKind) -> Self {
        match kind {
            GeometricChangeKind::Added => Self::Added,
            GeometricChangeKind::Removed => Self::Removed,
            GeometricChangeKind::Moved(delta) => Self::Moved {
                delta: Delta2Dto::from(*delta),
            },
            GeometricChangeKind::ExtentChanged => Self::ExtentChanged,
            GeometricChangeKind::SkylineChanged => Self::SkylineChanged,
            GeometricChangeKind::Reparented => Self::Reparented,
            GeometricChangeKind::SystemChanged => Self::SystemChanged,
            GeometricChangeKind::PageChanged => Self::PageChanged,
            GeometricChangeKind::BreakChanged {
                before_pieces,
                after_pieces,
            } => Self::BreakChanged {
                before_pieces: *before_pieces,
                after_pieces: *after_pieces,
            },
            GeometricChangeKind::UnmatchedAmbiguous {
                before_side,
                candidates,
            } => Self::UnmatchedAmbiguous {
                before_side: *before_side,
                candidates: candidates.iter().map(GrobIdDto::from).collect(),
            },
        }
    }
}

/// Mirrors [`GeometryChange`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GeometryChangeDto {
    /// [`GeometryChange::before`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub before: Option<GrobIdDto>,
    /// [`GeometryChange::after`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub after: Option<GrobIdDto>,
    /// [`GeometryChange::tier`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub tier: Option<MatchTierDto>,
    /// [`GeometryChange::kind`].
    pub kind: GeometricChangeKindDto,
}

impl From<&GeometryChange> for GeometryChangeDto {
    fn from(change: &GeometryChange) -> Self {
        Self {
            before: change.before.as_ref().map(GrobIdDto::from),
            after: change.after.as_ref().map(GrobIdDto::from),
            tier: change.tier.map(MatchTierDto::from),
            kind: GeometricChangeKindDto::from(&change.kind),
        }
    }
}

/// Mirrors [`Aggregate`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AggregateDto {
    /// [`Aggregate::added`].
    pub added: usize,
    /// [`Aggregate::removed`].
    pub removed: usize,
    /// [`Aggregate::moved`].
    pub moved: usize,
    /// [`Aggregate::break_changes`].
    pub break_changes: usize,
}

impl From<&Aggregate> for AggregateDto {
    fn from(aggregate: &Aggregate) -> Self {
        Self {
            added: aggregate.added,
            removed: aggregate.removed,
            moved: aggregate.moved,
            break_changes: aggregate.break_changes,
        }
    }
}

/// One page's aggregate, named rather than left as a `(u32, Aggregate)` map entry with an
/// implicit key — `BTreeMap<u32, AggregateDto>` itself crosses the wire fine (JSON object keys are
/// always strings, and `serde_json`/`json-schema-to-typescript` both handle a numeric-keyed map as
/// a string-keyed `Record` without issue), so this type exists only for [`GeometryDiffDto::by_page`]'s
/// own field, not as a workaround.
pub type PageAggregateMapDto = BTreeMap<u32, AggregateDto>;

/// Mirrors [`PolicyViolation`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PolicyViolationDto {
    /// [`PolicyViolation::change`].
    pub change: GeometryChangeDto,
    /// [`PolicyViolation::reason`].
    pub reason: String,
}

impl From<&PolicyViolation> for PolicyViolationDto {
    fn from(violation: &PolicyViolation) -> Self {
        Self {
            change: GeometryChangeDto::from(&violation.change),
            reason: violation.reason.clone(),
        }
    }
}

/// Mirrors [`PolicyResult`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PolicyResultDto {
    /// [`PolicyResult::violations`].
    pub violations: Vec<PolicyViolationDto>,
    /// [`PolicyResult::passed`] — a computed convenience, not a decision: `true` exactly when
    /// `violations` is empty.
    pub passed: bool,
}

impl From<&PolicyResult> for PolicyResultDto {
    fn from(result: &PolicyResult) -> Self {
        Self {
            violations: result
                .violations
                .iter()
                .map(PolicyViolationDto::from)
                .collect(),
            passed: result.passed(),
        }
    }
}

/// Mirrors [`GeometryDiff`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct GeometryDiffDto {
    /// [`GeometryDiff::changes`].
    pub changes: Vec<GeometryChangeDto>,
    /// [`GeometryDiff::by_page`].
    pub by_page: PageAggregateMapDto,
    /// [`GeometryDiff::completeness`].
    pub completeness: AnalysisCompletenessDto,
    /// [`GeometryDiff::policy_result`].
    pub policy_result: PolicyResultDto,
}

impl From<&GeometryDiff> for GeometryDiffDto {
    fn from(diff: &GeometryDiff) -> Self {
        Self {
            changes: diff.changes.iter().map(GeometryChangeDto::from).collect(),
            by_page: diff
                .by_page
                .iter()
                .map(|(page, aggregate)| (*page, AggregateDto::from(aggregate)))
                .collect(),
            completeness: AnalysisCompletenessDto::from(&diff.completeness),
            policy_result: PolicyResultDto::from(&diff.policy_result),
        }
    }
}

/// Mirrors [`DiffPolicy`] — request-side, so a caller may state a regression policy explicitly (the
/// before/after mode, and the desktop regression checks).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DiffPolicyDto {
    /// [`DiffPolicy::ignored_grob_types`].
    #[serde(default)]
    pub ignored_grob_types: Vec<String>,
    /// [`DiffPolicy::tolerance`], in staff spaces.
    #[serde(default)]
    pub tolerance: f64,
    /// [`DiffPolicy::reflow_is_failure`].
    #[serde(default)]
    pub reflow_is_failure: bool,
    /// [`DiffPolicy::allowed_additions`].
    #[serde(default)]
    pub allowed_additions: Vec<String>,
    /// [`DiffPolicy::allowed_removals`].
    #[serde(default)]
    pub allowed_removals: Vec<String>,
}

/// The inverse of [`DiffPolicyDto`], matching [`resolve_breakpoint_spec`]'s own convention.
#[must_use]
pub fn resolve_diff_policy(dto: &DiffPolicyDto) -> DiffPolicy {
    DiffPolicy {
        ignored_grob_types: dto.ignored_grob_types.clone(),
        tolerance: dto.tolerance,
        reflow_is_failure: dto.reflow_is_failure,
        allowed_additions: dto.allowed_additions.clone(),
        allowed_removals: dto.allowed_removals.clone(),
    }
}

/// `trace/diff`'s parameters: two already-indexed builds, before and after.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DiffParamsDto {
    /// The `before` build.
    pub before_build: String,
    /// The `after` build.
    pub after_build: String,
    /// The regression policy to judge the diff against. `None` selects [`DiffPolicy::default`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub policy: Option<DiffPolicyDto>,
}

/// `trace/diff`'s response — `None` when either build names no indexed build. A genuine refusal
/// (mismatched staff size, [`grobtrace::diff::DiffError::StaffSizeMismatch`]) is a real
/// [`crate::envelope::BridgeError`] instead, per this crate's own EH-4 convention for a refusal
/// versus an absence.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DiffResultDto {
    /// The diff, when both builds were found.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub diff: Option<GeometryDiffDto>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn trace_corruption_remains_partial_on_the_wire() {
        let dto = CompletenessDto::from(&TraceCompleteness::Partial(PartialReason::CorruptRecord));
        let json = serde_json::to_value(&dto).unwrap();
        assert_eq!(json["kind"], "partial");
        assert_eq!(json["reason"], "corrupt-record");
        assert_eq!(
            serde_json::from_value::<CompletenessDto>(json).unwrap(),
            dto
        );
    }

    #[test]
    fn an_unresolved_chain_carries_no_winner_on_the_wire() {
        let dto = ProvenanceChainDto {
            grob: GrobIdDto::from(&groblens::manifest::GrobId {
                grob_type: "NoteHead".to_owned(),
                context_path: vec![],
                moment: groblens::manifest::ProbeMoment::zero(),
                ordinal: 0,
                piece: None,
            }),
            property_path: vec!["color".to_owned()],
            observed: None,
            contributions: vec![],
            winner: None,
            completeness: CompletenessDto::Complete,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("winner").is_none());
    }

    #[test]
    fn every_disposition_variant_serializes_distinctly() {
        let variants = [
            ContributionDispositionDto::Applied,
            ContributionDispositionDto::Superseded,
            ContributionDispositionDto::Reverted,
            ContributionDispositionDto::Expired,
            ContributionDispositionDto::OutOfScope,
            ContributionDispositionDto::WrongContext,
            ContributionDispositionDto::DifferentTarget,
            ContributionDispositionDto::ObservedButNonCausal,
            ContributionDispositionDto::Unresolved,
        ];
        let mut seen = std::collections::HashSet::new();
        for variant in variants {
            let json = serde_json::to_value(variant).unwrap();
            assert!(seen.insert(json.as_str().unwrap().to_owned()));
        }
        assert_eq!(seen.len(), 9);
    }

    #[test]
    fn desired_value_has_no_callback_or_unrepresentable_case() {
        // Compile-time proof by exhaustive match: adding a case to `DesiredScalarDto` that does
        // not exist on `DesiredValue` would fail `From<&DesiredScalarDto> for DesiredValue`, and
        // this test exists so a reader sees *why* the two enums are not the same one.
        let dto = DesiredValueDto::Bool { value: true };
        assert_eq!(resolve_desired_value(&dto), DesiredValue::Bool(true));
    }

    #[test]
    fn a_list_folds_right_associatively_into_nested_pairs() {
        let dto = DesiredValueDto::List {
            values: vec![
                DesiredScalarDto::Number { value: 1.0 },
                DesiredScalarDto::Number { value: 2.0 },
                DesiredScalarDto::Number { value: 3.0 },
            ],
        };
        assert_eq!(
            resolve_desired_value(&dto),
            DesiredValue::Pair(
                Box::new(DesiredValue::Number(1.0)),
                Box::new(DesiredValue::Pair(
                    Box::new(DesiredValue::Number(2.0)),
                    Box::new(DesiredValue::Number(3.0)),
                )),
            )
        );
    }

    #[test]
    fn a_single_element_list_is_the_scalar_itself_not_a_pair() {
        let dto = DesiredValueDto::List {
            values: vec![DesiredScalarDto::Str {
                value: "solo".to_owned(),
            }],
        };
        assert_eq!(
            resolve_desired_value(&dto),
            DesiredValue::Str("solo".to_owned())
        );
    }

    #[test]
    fn analysis_completeness_partial_carries_its_gaps_on_the_wire() {
        let completeness = AnalysisCompleteness::Partial(vec![MissingEvidence::new(
            "grob-extent",
            "always zero today",
        )]);
        let dto = AnalysisCompletenessDto::from(&completeness);
        let AnalysisCompletenessDto::Partial { gaps } = dto else {
            panic!("expected Partial");
        };
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].capability, "grob-extent");
    }

    #[test]
    fn a_collision_with_no_responsible_participant_omits_the_field_on_the_wire() {
        let dto = CollisionDto {
            participants: vec![],
            contact: ContactKindDto::Collision,
            kind: CollisionKindDto::NoteStem,
            penetration: -0.2,
            interval: IntervalDto {
                start: 0.0,
                end: 1.0,
            },
            severity: CollisionSeverityDto::Medium,
            responsible: None,
            evidence: vec![],
            completeness: AnalysisCompletenessDto::Complete,
        };
        let json = serde_json::to_value(&dto).unwrap();
        assert!(json.get("responsible").is_none());
    }

    #[test]
    fn collision_kind_other_preserves_both_grob_types() {
        let kind = CollisionKind::Other {
            left: "Foo".to_owned(),
            right: "Bar".to_owned(),
        };
        let dto = CollisionKindDto::from(&kind);
        assert_eq!(
            dto,
            CollisionKindDto::Other {
                left: "Foo".to_owned(),
                right: "Bar".to_owned(),
            }
        );
    }

    #[test]
    fn every_scheme_value_variant_serializes_with_a_distinct_kind_tag() {
        let values = [
            SchemeValueDto::Bool { value: true },
            SchemeValueDto::Integer {
                value: "170141183460469231731687303715884105727".to_owned(),
            },
            SchemeValueDto::Rational {
                value: "1/2".to_owned(),
            },
            SchemeValueDto::Float { value: 1.5 },
            SchemeValueDto::String {
                value: "hi".to_owned(),
            },
            SchemeValueDto::Symbol {
                value: "car".to_owned(),
            },
            SchemeValueDto::List { values: vec![] },
            SchemeValueDto::ImproperList {
                values: vec![],
                tail: SchemeLeafDto::Truncated,
            },
            SchemeValueDto::Grob {
                display: "#<Grob NoteHead>".to_owned(),
            },
            SchemeValueDto::Context {
                names: vec!["Voice".to_owned()],
            },
            SchemeValueDto::Opaque {
                type_name: "<foo>".to_owned(),
                display: "bar".to_owned(),
            },
            SchemeValueDto::Truncated,
        ];
        let mut seen = std::collections::HashSet::new();
        for value in values {
            let json = serde_json::to_value(&value).unwrap();
            seen.insert(json["kind"].as_str().unwrap().to_owned());
        }
        assert_eq!(seen.len(), 12, "every variant must have a distinct tag");
    }

    #[test]
    fn a_nested_scheme_list_renders_as_bounded_display_text_not_as_a_second_typed_level() {
        // The exact regression this type's own doc names: `cargo xtask gen-ts` stack-overflowed
        // on a naively self-referential `SchemeValueDto`. This test pins the flattened shape that
        // replaced it — a nested list becomes a `SchemeLeafDto::List { display, count }`, never a
        // recursive `SchemeValueDto`.
        let nested = SchemeValue::List(vec![SchemeValue::Integer(1), SchemeValue::Integer(2)]);
        let outer = SchemeValue::List(vec![nested]);
        let SchemeValueDto::List { values } = SchemeValueDto::from(&outer) else {
            panic!("expected List");
        };
        assert_eq!(values.len(), 1);
        assert_eq!(
            values[0],
            SchemeLeafDto::List {
                display: "List([Integer(1), Integer(2)])".to_owned(),
                count: 2,
            }
        );
    }

    #[test]
    fn resolve_breakpoint_spec_round_trips_every_field() {
        let dto = BreakpointSpecDto {
            grob_type: Some("NoteHead".to_owned()),
            property: Some("color".to_owned()),
            context_prefix: Some(vec!["Voice=one".to_owned()]),
            hit_count: Some(3),
        };
        let spec = resolve_breakpoint_spec(&dto);
        assert_eq!(spec.grob_type.as_deref(), Some("NoteHead"));
        assert_eq!(spec.property.as_deref(), Some("color"));
        assert_eq!(spec.hit_count, Some(3));
    }

    #[test]
    fn a_breakpoint_snapshot_always_reports_callback_entry_as_unsupported() {
        let completeness = AnalysisCompleteness::Unsupported("callback-entry".to_owned());
        let dto = AnalysisCompletenessDto::from(&completeness);
        assert_eq!(
            dto,
            AnalysisCompletenessDto::Unsupported {
                capability: "callback-entry".to_owned(),
            }
        );
    }

    #[test]
    fn diff_policy_resolves_to_the_real_type_field_for_field() {
        let dto = DiffPolicyDto {
            ignored_grob_types: vec!["Beam".to_owned()],
            tolerance: 0.05,
            reflow_is_failure: true,
            allowed_additions: vec!["Fingering".to_owned()],
            allowed_removals: vec![],
        };
        let policy = resolve_diff_policy(&dto);
        assert_eq!(policy.ignored_grob_types, vec!["Beam".to_owned()]);
        assert!((policy.tolerance - 0.05).abs() < f64::EPSILON);
        assert!(policy.reflow_is_failure);
    }

    #[test]
    fn geometry_diff_by_page_uses_the_after_builds_page_number_as_a_string_keyed_map() {
        // `BTreeMap<u32, AggregateDto>` crosses the wire as a plain JSON object — pinned here so a
        // future change does not silently swap this for an array of entries.
        let mut by_page = PageAggregateMapDto::new();
        by_page.insert(
            2,
            AggregateDto {
                added: 1,
                removed: 0,
                moved: 0,
                break_changes: 0,
            },
        );
        let json = serde_json::to_value(&by_page).unwrap();
        assert_eq!(json["2"]["added"], 1);
    }
}
