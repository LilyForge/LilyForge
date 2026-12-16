// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`ProvenanceChain`] construction: [`provenance`] orders the default, every static candidate,
//! and the observed value into contributions, states which one won, and states why the others did
//! not — never a cause the collected evidence does not support.

use std::collections::BTreeMap;

use groblens::manifest::{GrobId, GrobRecord};
use lilycore::span::Span;
use lilyparse::builtins::schema::SchemeValue;
use lilyparse::builtins::BuiltinDb;
use lilyparse::semantic::OverrideKind;

use crate::trace::{
    ObservationPhase, PropertyValue as TracePropertyValue, TraceCompleteness, TraceEvent,
    TraceEventKind,
};

use super::correlate::{Candidate, ContextCompatibility, CorrelationIndex, StackFate};

/// A property value carried by a [`ProvenanceContribution`], unified across the two source
/// formats a chain draws from ([`groblens::manifest::PropertyValue`] for the observed/default
/// side, [`crate::trace::PropertyValue`] for trace-derived contributions) so a caller reads one
/// shape regardless of which evidence produced it.
#[derive(Debug, Clone, PartialEq)]
pub enum ObservedValue {
    /// A plain boolean.
    Bool(bool),
    /// A plain number.
    Number(f64),
    /// A plain symbol.
    Symbol(String),
    /// A plain string.
    Str(String),
    /// A genuine two-element cons cell.
    Pair(Box<ObservedValue>, Box<ObservedValue>),
    /// An opaque callback, named when the probe could recover a name.
    Callback(Option<String>),
    /// A shape none of this ecosystem's `PropertyValue` types can carry — an honest limit, not a
    /// missing case.
    Unrepresentable,
}

impl From<&groblens::manifest::PropertyValue> for ObservedValue {
    fn from(value: &groblens::manifest::PropertyValue) -> Self {
        match value {
            groblens::manifest::PropertyValue::Number(n) => Self::Number(*n),
            groblens::manifest::PropertyValue::Symbol(s) => Self::Symbol(s.clone()),
            groblens::manifest::PropertyValue::Bool(b) => Self::Bool(*b),
            groblens::manifest::PropertyValue::Str(s) => Self::Str(s.clone()),
            groblens::manifest::PropertyValue::Pair(a, b) => Self::Pair(
                Box::new(Self::from(a.as_ref())),
                Box::new(Self::from(b.as_ref())),
            ),
            groblens::manifest::PropertyValue::Callback(name) => Self::Callback(Some(name.clone())),
            groblens::manifest::PropertyValue::Unrepresentable => Self::Unrepresentable,
        }
    }
}

impl From<&TracePropertyValue> for ObservedValue {
    fn from(value: &TracePropertyValue) -> Self {
        match value {
            TracePropertyValue::Bool(b) => Self::Bool(*b),
            TracePropertyValue::Number(n) => Self::Number(*n),
            TracePropertyValue::Symbol(s) => Self::Symbol(s.clone()),
            TracePropertyValue::Str(s) => Self::Str(s.clone()),
            TracePropertyValue::Pair(a, b) => Self::Pair(
                Box::new(Self::from(a.as_ref())),
                Box::new(Self::from(b.as_ref())),
            ),
            TracePropertyValue::Unrepresentable => Self::Unrepresentable,
        }
    }
}

impl From<&SchemeValue> for ObservedValue {
    fn from(value: &SchemeValue) -> Self {
        match value {
            SchemeValue::Bool(b) => Self::Bool(*b),
            SchemeValue::Number(n) => n.parse().map_or(Self::Unrepresentable, Self::Number),
            SchemeValue::Symbol(s) => Self::Symbol(s.clone()),
            SchemeValue::Str(s) => Self::Str(s.clone()),
            SchemeValue::Pair(a, b) => Self::Pair(
                Box::new(Self::from(a.as_ref())),
                Box::new(Self::from(b.as_ref())),
            ),
            SchemeValue::Callback(name) => Self::Callback(Some(name.clone())),
            SchemeValue::List(_) | SchemeValue::Other(_) => Self::Unrepresentable,
        }
    }
}

/// Where a `ProvenanceChain`'s claim can be checked again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvidenceRef {
    /// A static source span.
    Source(Span),
    /// A trace record, by sequence number within the chain's own build.
    Trace {
        /// The record's sequence number.
        sequence: u64,
    },
    /// A field of the grob manifest record.
    Manifest(String),
    /// A `BuiltinDb` record — the grob type/property name it names.
    Builtin(String),
    /// A specific grob's geometry, as measured by `groblens` — the evidence shape
    /// `crate::collision`, `crate::spacing` and `crate::diff` cite: which grob, and which field of
    /// it (`"extent"`, `"absolute-position"`, `"skyline"`) the claim rests on. Kept distinct from
    /// [`EvidenceRef::Manifest`], which names a field with no grob attached — a geometric claim
    /// about *this specific grob's* box is not the same evidence as a claim about the manifest
    /// format in general.
    Geometry {
        /// Which grob the cited geometry belongs to.
        grob: GrobId,
        /// Which geometric field: `"extent"`, `"absolute-position"`, or `"skyline"`.
        field: String,
    },
}

/// What kind of source contributed a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ContributionOrigin {
    /// The version-appropriate grob-description default.
    BuiltinDefault,
    /// A persistent `\override`.
    Override,
    /// A `\once \override` or `\once \set`.
    Once,
    /// A `\tweak` attached to one music event.
    Tweak,
    /// A `\revert` — reported as a contribution in its own right so "why did this not change
    /// here" has an answer, never silently absorbed into the entry it restores.
    Revert,
    /// A `\set` context-property assignment.
    ContextSet,
    /// A grob-creation event from the trace stream.
    GrobCreated,
    /// An engraver assignment from the trace stream.
    EngraverAssigned,
    /// A non-forcing property observation from the trace stream — the raw slot's already-resolved
    /// value at the moment the probe looked (`crate::trace::TraceEventKind::PropertyObserved`).
    /// Distinct from [`ContributionOrigin::GrobCreated`], which these observations were once
    /// reported as: an observed value is corroborating evidence about the property, not a record
    /// that the grob came into existence.
    PropertyObserved,
}

/// Why a contribution did or did not win.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContributionDisposition {
    /// This contribution is the chain's winner.
    Applied,
    /// Pushed, then buried under a later persistent override that was never reverted back to
    /// this one.
    Superseded,
    /// Removed by a later `\revert`.
    Reverted,
    /// A `\once` scoped past its own musical moment.
    Expired,
    /// Outside the runtime instance's own scope (an unrelated broken-spanner piece, a different
    /// music event).
    OutOfScope,
    /// The site's static context does not match the runtime grob's own context path.
    WrongContext,
    /// Matches by property path but targets a different grob.
    DifferentTarget,
    /// Runtime data confirms this candidate exists but does not confirm it caused the observed
    /// value — a `\set` with no observed engraver/callback dependency link.
    ObservedButNonCausal,
    /// Available data cannot place this candidate — never silently promoted to a winner.
    Unresolved,
}

/// One entry in a [`ProvenanceChain`].
#[derive(Debug, Clone)]
pub struct ProvenanceContribution {
    /// What kind of source this is.
    pub origin: ContributionOrigin,
    /// The value it would contribute, when representable.
    pub value: Option<ObservedValue>,
    /// Its static source span, when it has one.
    pub source_span: Option<Span>,
    /// Trace records confirming or describing it.
    pub trace_events: Vec<u64>,
    /// Whether it won.
    pub disposition: ContributionDisposition,
    /// A machine-readable-ish, human-composable reason — never rendered prose on its own (see
    /// `super::explain`), but stable enough for a test or a caller to match on.
    pub reason: String,
    /// Every piece of evidence backing this contribution's `disposition` and `value`.
    pub evidence: Vec<EvidenceRef>,
}

/// For one property of one grob: the ordered record of every source that could have contributed
/// to its final value, which one won, and why the others did not.
#[derive(Debug, Clone)]
pub struct ProvenanceChain {
    /// Which grob this chain is about.
    pub grob: GrobId,
    /// Which property.
    pub property_path: Vec<String>,
    /// The final value, from the manifest/trace — never re-derived by evaluating Scheme.
    pub observed: Option<ObservedValue>,
    /// Every contribution considered, in evaluation order (default first).
    pub contributions: Vec<ProvenanceContribution>,
    /// The index into `contributions` that won, when exactly one candidate is uniquely supported.
    pub winner: Option<usize>,
    /// Whether the trace evidence behind this chain is known to be complete.
    pub completeness: TraceCompleteness,
}

/// Everything [`provenance`] needs. Borrowed, not owned: a caller typically holds a `Snapshot`,
/// a `GrobTree`/manifest records, and an already-parsed trace event list, and this input simply
/// borrows all of them for the duration of one query.
#[derive(Debug)]
pub struct ProvenanceInput<'a> {
    /// The grob to explain.
    pub grob: GrobId,
    /// The property path to explain.
    pub property_path: Vec<String>,
    /// This grob's own manifest record, when present.
    pub grob_record: Option<&'a GrobRecord>,
    /// The version-matched builtin database, for the grob-description default.
    pub builtin_db: &'a BuiltinDb,
    /// The runtime/static correlation index.
    pub correlation: &'a CorrelationIndex<'a>,
    /// This build's own source map (grob -> attached span), when available — used to confirm
    /// `\tweak`/`\once` candidates against the grob's own attachment point.
    pub source_map: Option<&'a groblens::sourcemap::GrobSourceMap>,
    /// Every trace event for this build, already parsed.
    pub trace_events: &'a [TraceEvent],
    /// The trace stream's own completeness, carried through unchanged — a chain built from a
    /// partial trace must say so.
    pub trace_completeness: TraceCompleteness,
}

/// Why [`provenance`] could not build a chain at all — distinct from a chain that legitimately
/// has no winner, which is not an error (see the module documentation and
/// [`ProvenanceChain::winner`]).
#[derive(Debug, thiserror::Error)]
pub enum ProvenanceError {
    /// No `BuiltinDb` entry exists for this grob type at all — the type name itself is
    /// unrecognised, not merely lacking this property.
    #[error("unknown grob type {0:?}")]
    UnknownGrobType(String),
}

/// Build the provenance chain for one property of one grob.
///
/// # Errors
///
/// [`ProvenanceError::UnknownGrobType`] when `input.grob.grob_type` has no `BuiltinDb` entry at
/// all. Every other kind of incompleteness (no manifest record, no trace, an unresolved property)
/// is represented in the returned chain, not as an error — see the module documentation.
pub fn provenance(input: ProvenanceInput<'_>) -> Result<ProvenanceChain, ProvenanceError> {
    let ProvenanceInput {
        grob,
        property_path,
        grob_record,
        builtin_db,
        correlation,
        source_map,
        trace_events,
        trace_completeness,
    } = input;

    let description = builtin_db
        .grob(&grob.grob_type)
        .ok_or_else(|| ProvenanceError::UnknownGrobType(grob.grob_type.clone()))?;

    let mut contributions = Vec::new();

    // The default is a real candidate value source, not a decorative first row: with no override
    // anywhere, "the grob-description default" *is* the complete, fully-evidenced answer, and the
    // chain says so below by naming index 0 as the winner. It only competes when it has a value
    // to compete with — a property the grob description defines no default for (`NoteHead.color`
    // is one) contributes nothing, and is reported `Unresolved` rather than `Applied`, so the
    // chain never shows an "applied" row that carries no value and can never win.
    let default_value = default_property_value(description.properties.iter(), &property_path);
    let (default_disposition, default_reason) = if default_value.is_some() {
        (
            ContributionDisposition::Applied,
            "the grob-description default".to_owned(),
        )
    } else {
        (
            ContributionDisposition::Unresolved,
            "the grob description defines no default for this property".to_owned(),
        )
    };
    contributions.push(ProvenanceContribution {
        origin: ContributionOrigin::BuiltinDefault,
        value: default_value.as_ref().map(ObservedValue::from),
        source_span: None,
        trace_events: Vec::new(),
        disposition: default_disposition,
        reason: default_reason,
        evidence: vec![EvidenceRef::Builtin(format!(
            "{}.{}",
            grob.grob_type,
            property_path.join(".")
        ))],
    });

    let target_span = source_map.and_then(|map| map.span_of(&grob));
    let candidates = correlation.candidates(&grob, &property_path);

    let mut top_eligible: Vec<usize> = Vec::new();
    for candidate in &candidates {
        let (disposition, reason) = classify_candidate(candidate, target_span);
        let index = contributions.len();
        if matches!(disposition, ContributionDisposition::Applied) {
            top_eligible.push(index);
        }
        contributions.push(build_contribution(candidate, disposition, reason));
    }

    contributions.extend(trace_contributions(trace_events, &grob, &property_path));

    let winner = match top_eligible.len() {
        1 => Some(top_eligible[0]),
        // Nothing overrode the property: the default wins, when it has a value to win with.
        0 => default_value.is_some().then_some(0),
        _ => {
            // Ambiguous: every contending contribution keeps its own `Applied` disposition (each
            // is individually well-supported), but the chain names no single winner — the
            // "never an arbitrary tie-break", applied literally.
            None
        }
    };
    if winner.is_none() && top_eligible.len() > 1 {
        for &index in &top_eligible {
            contributions[index].reason = format!(
                "{} (ambiguous: {} equally supported candidates)",
                contributions[index].reason,
                top_eligible.len()
            );
        }
    }
    if winner == Some(0) {
        // It won because nothing contended, and the summary reads better saying so than repeating
        // the origin phrase back at itself ("the grob-description default — the grob-description
        // default").
        "nothing in this source overrides it".clone_into(&mut contributions[0].reason);
    } else if !top_eligible.is_empty() && default_value.is_some() {
        // Only a default that had a value can have been superseded; one the grob description never
        // defined keeps its own "no default for this property" reason rather than being told it
        // lost a contest it was never in.
        contributions[0].disposition = ContributionDisposition::Superseded;
        "superseded by a later override".clone_into(&mut contributions[0].reason);
    }

    let observed = observed_value(grob_record, &property_path);

    Ok(ProvenanceChain {
        grob,
        property_path,
        observed,
        contributions,
        winner,
        completeness: trace_completeness,
    })
}

fn default_property_value<'a>(
    properties: impl Iterator<Item = (&'a String, &'a SchemeValue)>,
    property_path: &[String],
) -> Option<SchemeValue> {
    let head = property_path.first()?;
    let mut value = properties
        .filter(|(name, _): &(&'a String, &'a SchemeValue)| *name == head)
        .map(|(_, value)| value.clone())
        .next()?;
    for segment in &property_path[1..] {
        value = nested_alist_lookup(&value, segment)?;
    }
    Some(value)
}

/// A shallow, best-effort walk into a nested `SchemeValue::List`/`Pair` alist for a multi-segment
/// property path (`bound-details.left.text`). Real, not fabricated: it only returns a value it
/// actually found by structural traversal — a path segment absent from the structure yields
/// `None`, never a guess.
fn nested_alist_lookup(value: &SchemeValue, key: &str) -> Option<SchemeValue> {
    match value {
        SchemeValue::List(items) => items.iter().find_map(|item| match item {
            SchemeValue::Pair(car, cdr) => match car.as_ref() {
                SchemeValue::Symbol(s) if s == key => Some(cdr.as_ref().clone()),
                _ => None,
            },
            _ => None,
        }),
        SchemeValue::Pair(car, cdr) => match car.as_ref() {
            SchemeValue::Symbol(s) if s == key => Some(cdr.as_ref().clone()),
            _ => None,
        },
        _ => None,
    }
}

fn classify_candidate(
    candidate: &Candidate<'_>,
    target_span: Option<Span>,
) -> (ContributionDisposition, String) {
    match &candidate.context {
        ContextCompatibility::Mismatch { context_type } => {
            return (
                ContributionDisposition::WrongContext,
                format!("issued in a {context_type} context the runtime grob is not inside"),
            );
        }
        ContextCompatibility::OtherInstance { issued_in } => {
            return (
                ContributionDisposition::WrongContext,
                format!(
                    "issued in {}, where the music after it was engraved — not this grob's context",
                    issued_in.join("/")
                ),
            );
        }
        ContextCompatibility::Ambient | ContextCompatibility::Matches { .. } => {}
    }

    match candidate.stack_fate {
        StackFate::AfterTarget => (
            ContributionDisposition::OutOfScope,
            "the statement follows this grob's source attachment in the same file".to_owned(),
        ),
        StackFate::Superseded => (
            ContributionDisposition::Superseded,
            "buried under a later override before this grob was created".to_owned(),
        ),
        StackFate::Reverted => (
            ContributionDisposition::Reverted,
            "removed by a later \\revert before this grob was created".to_owned(),
        ),
        StackFate::Top => (
            ContributionDisposition::Applied,
            "the top of the override stack at this grob's context".to_owned(),
        ),
        StackFate::OnceEligible => classify_once_or_event_scoped(candidate, target_span),
    }
}

fn classify_once_or_event_scoped(
    candidate: &Candidate<'_>,
    target_span: Option<Span>,
) -> (ContributionDisposition, String) {
    match candidate.source.site.kind {
        OverrideKind::Set => (
            ContributionDisposition::ObservedButNonCausal,
            "a \\set context-property assignment with no observed engraver dependency linking \
             it to this grob property"
                .to_owned(),
        ),
        // Both forms ask the same question — "did this site decorate the music event this grob
        // came from?" — but they must ask it against different spans.
        //
        // A `\tweak` is answered by its own `scope`: LilyPond gives the music event a `\tweak`
        // decorates an origin *inside* the `\tweak`'s own source text, so the grob's textedit
        // span really does land within it. A `\once` is not: its `scope` ends at the end of
        // `\once \override ...`, and the note it affects begins after that, so testing
        // containment against `scope` rejected **every** `\once` there has ever been. That is
        // what `OverrideSite::applies_to` — the span of the music the `\once` actually takes
        // effect on — exists to answer. `docs/GROBTRACE.md` §"`\once` eligibility" records the
        // measurement.
        OverrideKind::Tweak | OverrideKind::Once => {
            let attachment = if candidate.source.site.kind == OverrideKind::Once {
                candidate.source.site.applies_to
            } else {
                Some(candidate.source.site.scope)
            };
            match (attachment, target_span) {
                (None, _) => (
                    ContributionDisposition::OutOfScope,
                    "no music expression follows this \\once, so it takes effect on nothing"
                        .to_owned(),
                ),
                (Some(attachment), Some(span))
                    if span.file == candidate.source.file
                        && attachment.contains_range(span.range) =>
                {
                    (
                        ContributionDisposition::Applied,
                        "attached to the music event that created this grob".to_owned(),
                    )
                }
                (Some(_), Some(_)) => (
                    ContributionDisposition::OutOfScope,
                    "attached to a different music event than the one that created this grob"
                        .to_owned(),
                ),
                (Some(_), None) => (
                    ContributionDisposition::Unresolved,
                    "no source attachment is available to confirm which event this grob came from"
                        .to_owned(),
                ),
            }
        }
        _ => (
            ContributionDisposition::Unresolved,
            "could not be placed in the override stack".to_owned(),
        ),
    }
}

fn build_contribution(
    candidate: &Candidate<'_>,
    disposition: ContributionDisposition,
    reason: String,
) -> ProvenanceContribution {
    let origin = match candidate.source.site.kind {
        OverrideKind::Override => ContributionOrigin::Override,
        OverrideKind::Once => ContributionOrigin::Once,
        OverrideKind::Tweak => ContributionOrigin::Tweak,
        OverrideKind::Set => ContributionOrigin::ContextSet,
        OverrideKind::Revert => ContributionOrigin::Revert,
    };
    ProvenanceContribution {
        origin,
        value: None,
        source_span: Some(candidate.source.span()),
        trace_events: Vec::new(),
        disposition,
        reason,
        evidence: vec![EvidenceRef::Source(candidate.source.span())],
    }
}

/// The corroborating, never-competing trace half of a chain: property observations of *this*
/// grob and *this* property, plus one collapsed row per distinct grob-creation/engraver-assignment
/// fact about the grob's type.
///
/// # Why the two halves are attached on different terms
///
/// `PropertyObserved` carries a full runtime identity — context path, ordinal, piece — so it can
/// be, and is, matched to one exact grob; it also names the property it observed, so an
/// observation of a *different* property is not evidence in this chain and is dropped.
///
/// `GrobCreated`/`EngraverAssigned` carry none of that: they are emitted from the acknowledger,
/// before the context-path cache exists for the grob, and `crate::trace::TraceEvent`'s own fields
/// document that they have no `context_path`, `moment`, `ordinal` or `piece`. Matching them on
/// grob type is therefore the only match available — and, taken per event, it attached *every*
/// `NoteHead` creation in the build to *every* `NoteHead`'s chain, which is what a reader saw as
/// dozens of identical "corroborating evidence" rows. They are collapsed here to one row per
/// distinct fact, whose reason says plainly that the fact is about the grob **type**, not about
/// this grob, and how many events it stands for. Dropping them entirely would be the other honest
/// option; keeping one accurately-labelled row keeps the genuinely useful answer ("which engraver
/// makes these") without implying a per-grob attribution the data cannot support.
fn trace_contributions(
    trace_events: &[TraceEvent],
    grob: &GrobId,
    property_path: &[String],
) -> Vec<ProvenanceContribution> {
    let mut contributions = Vec::new();
    // Key: the distinct type-level fact. Value: (first sequence seen, how many events shared it).
    let mut type_level: BTreeMap<(ContributionOrigin, Option<String>), (u64, usize)> =
        BTreeMap::new();

    for event in trace_events {
        match &event.kind {
            TraceEventKind::PropertyObserved {
                grob_type,
                property,
                value,
                phase,
            } => {
                let concerns_this_grob = *grob_type == grob.grob_type && event.concerns(grob);
                // A single grob-property name: an observation can only ever speak to the head of
                // a nested path (`crate::trace::TraceEventKind::PropertyObserved`'s own doc).
                let concerns_this_property =
                    property_path.first().is_some_and(|head| property == head);
                if !concerns_this_grob
                    || !concerns_this_property
                    || *phase == ObservationPhase::Unresolved
                {
                    continue;
                }
                contributions.push(ProvenanceContribution {
                    origin: ContributionOrigin::PropertyObserved,
                    value: value.as_ref().map(ObservedValue::from),
                    source_span: None,
                    trace_events: vec![event.sequence],
                    disposition: ContributionDisposition::ObservedButNonCausal,
                    reason: "the raw slot's already-resolved value when the probe looked — \
                             corroborating runtime evidence, not itself a candidate value source"
                        .to_owned(),
                    evidence: vec![EvidenceRef::Trace {
                        sequence: event.sequence,
                    }],
                });
            }
            TraceEventKind::GrobCreated { grob_type } if *grob_type == grob.grob_type => {
                let entry = type_level
                    .entry((ContributionOrigin::GrobCreated, None))
                    .or_insert((event.sequence, 0));
                entry.1 += 1;
            }
            TraceEventKind::EngraverAssigned {
                grob_type,
                engraver,
            } if *grob_type == grob.grob_type => {
                let entry = type_level
                    .entry((ContributionOrigin::EngraverAssigned, Some(engraver.clone())))
                    .or_insert((event.sequence, 0));
                entry.1 += 1;
            }
            _ => {}
        }
    }

    for ((origin, engraver), (sequence, count)) in type_level {
        contributions.push(ProvenanceContribution {
            origin,
            value: engraver.map(ObservedValue::Symbol),
            source_span: None,
            trace_events: vec![sequence],
            disposition: ContributionDisposition::ObservedButNonCausal,
            reason: format!(
                "about every {} in this build ({count} event{}), not this one: the trace carries \
                 no per-grob identity on this event kind",
                grob.grob_type,
                if count == 1 { "" } else { "s" }
            ),
            evidence: vec![EvidenceRef::Trace { sequence }],
        });
    }

    contributions
}

fn observed_value(
    grob_record: Option<&GrobRecord>,
    property_path: &[String],
) -> Option<ObservedValue> {
    let record = grob_record?;
    let head = property_path.first()?;
    record
        .properties
        .iter()
        .find(|(name, _)| name == head)
        .map(|(_, value)| ObservedValue::from(value))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashMap;

    use groblens::manifest::{GrobId, ProbeMoment, RawGeometry};
    use lilycore::id::FileId;
    use lilycore::text::Text;
    use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
    use lilyparse::semantic::{collect_override_sites, ContextTree};

    use super::super::correlate::{CorrelationIndex, SourceSite};
    use super::*;
    use crate::trace::TraceCompleteness;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("the embedded 2.26 db")
    }

    fn analyse(source: &str) -> (ContextTree, Vec<SourceSite>) {
        let text = Text::from_str(source).expect("valid UTF-8 fixture source");
        let parse = lilyparse::parse(&text);
        let root = parse.syntax();
        let tree = ContextTree::build(&root, db());
        let raw = collect_override_sites(&root, &tree);
        let file = FileId::from_raw(0);
        let sites = raw
            .into_iter()
            .map(|site| SourceSite {
                file,
                site,
                file_order: 0,
            })
            .collect();
        (tree, sites)
    }

    fn note_head() -> GrobId {
        GrobId {
            grob_type: "NoteHead".to_owned(),
            context_path: Vec::new(),
            moment: ProbeMoment::zero(),
            ordinal: 0,
            piece: None,
        }
    }

    fn record(id: &GrobId, value: groblens::manifest::PropertyValue) -> GrobRecord {
        GrobRecord {
            id: id.clone(),
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: None,
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: vec![("color".to_owned(), value)],
            obj_id: 0,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    fn once_site_and_target(source: &str) -> (Vec<SourceSite>, Span) {
        let (_, sites) = analyse(source);
        let site = sites
            .iter()
            .find(|s| s.site.kind == OverrideKind::Once)
            .expect("the fixture has a \\once site")
            .clone();
        let applies_to = site.site.applies_to.expect("a following music expression");
        let target = Span {
            file: FileId::from_raw(0),
            range: applies_to,
        };
        (vec![site], target)
    }

    /// The regression the Grob Inspector surfaced: `\once \override NoteHead.color = #red`
    /// followed by the note it colours was reported `out-of-scope` — for *every* grob, always.
    /// The eligibility test asked whether the grob's own source span sat inside the `\once`
    /// statement's span, which it never can: the note begins after the statement ends.
    #[test]
    fn a_once_applies_to_the_grob_from_the_music_it_precedes() {
        let (sites, target) =
            once_site_and_target("{ c4 \\once \\override NoteHead.color = #red d4 e4 }");
        let candidate = Candidate {
            source: &sites[0],
            stack_fate: StackFate::OnceEligible,
            context: ContextCompatibility::Ambient,
        };

        let (disposition, reason) = classify_candidate(&candidate, Some(target));

        assert_eq!(disposition, ContributionDisposition::Applied);
        assert_eq!(reason, "attached to the music event that created this grob");
    }

    #[test]
    fn a_once_is_out_of_scope_for_a_grob_from_other_music() {
        // Two `\once` sites, each in front of its own note: the second one's target is a real,
        // parser-derived span for music the *first* one does not reach.
        let (_, sites) = analyse(
            "{ \\once \\override NoteHead.color = #red c4 \\once \\override NoteHead.color = #blue d4 }",
        );
        let once: Vec<&SourceSite> = sites
            .iter()
            .filter(|s| s.site.kind == OverrideKind::Once)
            .collect();
        assert_eq!(once.len(), 2);
        let elsewhere = Span {
            file: FileId::from_raw(0),
            range: once[1]
                .site
                .applies_to
                .expect("a following music expression"),
        };
        let candidate = Candidate {
            source: once[0],
            stack_fate: StackFate::OnceEligible,
            context: ContextCompatibility::Ambient,
        };

        let (disposition, _) = classify_candidate(&candidate, Some(elsewhere));

        assert_eq!(disposition, ContributionDisposition::OutOfScope);
    }

    /// With nothing overriding a property, "the grob-description default" is the complete answer —
    /// the chain used to mark that contribution `Applied` and then report **no winner**, so a
    /// reader saw an applied contribution under a banner saying nothing was uniquely supported.
    #[test]
    fn the_builtin_default_wins_when_nothing_overrides_it() {
        let (tree, sites) = analyse("{ c4 d4 }");
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let correlation = CorrelationIndex::build(trees, &sites);

        let chain = provenance(ProvenanceInput {
            grob: note_head(),
            property_path: vec!["stencil".to_owned()],
            grob_record: None,
            builtin_db: db(),
            correlation: &correlation,
            source_map: None,
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        })
        .expect("NoteHead.stencil is a real property");

        assert_eq!(chain.contributions.len(), 1);
        assert_eq!(
            chain.contributions[0].disposition,
            ContributionDisposition::Applied
        );
        assert_eq!(chain.winner, Some(0));
        assert!(chain.contributions[0].value.is_some());
    }

    /// The other half of the same fix: a property the grob description defines no default for
    /// (`NoteHead.color` is one) must not be reported `Applied` with no value at all.
    #[test]
    fn a_property_with_no_builtin_default_is_unresolved_not_applied() {
        let (tree, sites) = analyse("{ c4 d4 }");
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let correlation = CorrelationIndex::build(trees, &sites);

        let chain = provenance(ProvenanceInput {
            grob: note_head(),
            property_path: vec!["color".to_owned()],
            grob_record: None,
            builtin_db: db(),
            correlation: &correlation,
            source_map: None,
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        })
        .expect("NoteHead.color is a real property");

        assert_eq!(chain.contributions[0].value, None);
        assert_eq!(
            chain.contributions[0].disposition,
            ContributionDisposition::Unresolved
        );
        assert_eq!(chain.winner, None);
    }

    fn envelope(sequence: u64, kind: TraceEventKind) -> TraceEvent {
        TraceEvent {
            sequence,
            build_id: crate::trace::BuildId::new("test-build"),
            context_path: Vec::new(),
            moment: None,
            ordinal: None,
            piece: None,
            kind,
            evidence: crate::trace::EvidenceLocation {
                build_id: crate::trace::BuildId::new("test-build"),
                sequence,
            },
        }
    }

    /// `GrobCreated`/`EngraverAssigned` carry no context path, ordinal or piece (see
    /// `TraceEvent`'s own field docs), so one per event attached *every* `NoteHead`'s creation in
    /// the build to *every* `NoteHead`'s chain — dozens of identical rows claiming to corroborate
    /// one grob. They collapse to one row per distinct fact, labelled for what it is.
    #[test]
    fn type_level_trace_events_collapse_to_one_row_each() {
        let events: Vec<TraceEvent> = (0..6)
            .map(|i| {
                envelope(
                    i,
                    if i % 2 == 0 {
                        TraceEventKind::GrobCreated {
                            grob_type: "NoteHead".to_owned(),
                        }
                    } else {
                        TraceEventKind::EngraverAssigned {
                            grob_type: "NoteHead".to_owned(),
                            engraver: "Note_heads_engraver".to_owned(),
                        }
                    },
                )
            })
            .collect();

        let contributions = trace_contributions(&events, &note_head(), &["color".to_owned()]);

        assert_eq!(
            contributions.len(),
            2,
            "one per distinct fact, not one per event"
        );
        assert!(contributions
            .iter()
            .all(|c| c.reason.contains("every NoteHead in this build (3 events)")));
        assert!(contributions
            .iter()
            .any(|c| c.origin == ContributionOrigin::GrobCreated));
        assert!(contributions
            .iter()
            .any(|c| c.origin == ContributionOrigin::EngraverAssigned));
    }

    /// A `PropertyObserved` event names the property it observed; one for a *different* property
    /// is not evidence in this chain, and one for this property is its own origin — not
    /// `GrobCreated`, which it used to be reported as.
    #[test]
    fn a_property_observation_is_filtered_by_property_and_labelled_as_itself() {
        let observed = |property: &str, sequence: u64| {
            envelope(
                sequence,
                TraceEventKind::PropertyObserved {
                    grob_type: "NoteHead".to_owned(),
                    property: property.to_owned(),
                    value: Some(crate::trace::PropertyValue::Symbol("red".to_owned())),
                    phase: ObservationPhase::Resolved,
                },
            )
        };
        let at_this_grob = |mut event: TraceEvent| {
            event.context_path.clone_from(&note_head().context_path);
            event.moment = Some(crate::trace::TraceMoment {
                main: note_head().moment.main,
                grace: note_head().moment.grace,
            });
            event.ordinal = Some(0);
            event
        };
        let for_this_property = at_this_grob(observed("color", 1));
        let for_another_property = at_this_grob(observed("stencil", 2));

        let contributions = trace_contributions(
            &[for_this_property, for_another_property],
            &note_head(),
            &["color".to_owned()],
        );

        assert_eq!(contributions.len(), 1);
        assert_eq!(
            contributions[0].origin,
            ContributionOrigin::PropertyObserved
        );
        assert_eq!(contributions[0].trace_events, vec![1]);
    }

    /// End to end through `provenance()`: two stacked overrides and a revert produce a chain whose
    /// winner is the *restored first override*, with the default, both pushes and the revert all
    /// present and each carrying a real source span.
    #[test]
    fn two_overrides_and_a_revert_restore_the_first_as_winner() {
        let (tree, sites) = analyse(
            "{ \\override NoteHead.color = #red c4 \\override NoteHead.color = #blue d4 \
             \\revert NoteHead.color e4 }",
        );
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let correlation = CorrelationIndex::build(trees, &sites);

        let grob = note_head();
        let grob_record = record(
            &grob,
            groblens::manifest::PropertyValue::Symbol("red".to_owned()),
        );

        let chain = provenance(ProvenanceInput {
            grob: grob.clone(),
            property_path: vec!["color".to_owned()],
            grob_record: Some(&grob_record),
            builtin_db: db(),
            correlation: &correlation,
            source_map: None,
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        })
        .expect("NoteHead.color is a real property");

        // default, override(red), override(blue), revert.
        assert_eq!(chain.contributions.len(), 4);
        assert_eq!(
            chain.contributions[0].origin,
            ContributionOrigin::BuiltinDefault
        );
        // `NoteHead.color` is a property the grob description defines no default for, so the
        // default row is `Unresolved` ("no default for this property"), not `Superseded`: nothing
        // was superseded, because there was never a value there to supersede. A property with a
        // real default *is* marked `Superseded` here — see
        // `the_builtin_default_wins_when_nothing_overrides_it` for the other side of the same rule.
        assert_eq!(
            chain.contributions[0].disposition,
            ContributionDisposition::Unresolved
        );
        assert_eq!(chain.contributions[1].origin, ContributionOrigin::Override);
        assert_eq!(
            chain.contributions[1].disposition,
            ContributionDisposition::Applied
        );
        assert_eq!(
            chain.contributions[2].disposition,
            ContributionDisposition::Reverted
        );
        assert_eq!(chain.contributions[3].origin, ContributionOrigin::Revert);
        assert_eq!(chain.winner, Some(1), "the restored first override wins");
        assert!(matches!(
            chain.contributions[1].evidence.as_slice(),
            [EvidenceRef::Source(_)]
        ));
        assert_eq!(
            chain.observed,
            Some(ObservedValue::Symbol("red".to_owned()))
        );
    }

    /// A matching-property override in the wrong context is retained as `WrongContext`, and is
    /// never the winner.
    #[test]
    fn a_wrong_context_override_never_wins() {
        let (tree, sites) = analyse("{ \\new Staff { \\override NoteHead.color = #red c4 } }");
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let correlation = CorrelationIndex::build(trees, &sites);

        // The runtime grob's own context path never mentions `Staff`.
        let grob = GrobId {
            context_path: vec!["Voice".to_owned(), "Lyrics".to_owned(), "Score".to_owned()],
            ..note_head()
        };

        let chain = provenance(ProvenanceInput {
            grob: grob.clone(),
            property_path: vec!["color".to_owned()],
            grob_record: None,
            builtin_db: db(),
            correlation: &correlation,
            source_map: None,
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        })
        .expect("NoteHead.color is a real property");

        assert_eq!(chain.winner, None, "no candidate is causally eligible");
        let override_contribution = chain
            .contributions
            .iter()
            .find(|c| c.origin == ContributionOrigin::Override)
            .expect("the override is still reported");
        assert_eq!(
            override_contribution.disposition,
            ContributionDisposition::WrongContext
        );
    }

    /// The Grob Inspector report: a note in the upper staff was given the lower staff's override
    /// as its winner, because both staves' voices are a `Voice` and neither variable names one.
    /// The build's own anchors show where the override acted, and it was not here.
    #[test]
    fn an_override_from_another_staff_never_wins() {
        let source = "upper = { c4 d4 }\n\
                      lower = { c4 \\override NoteHead.color = #red d4 }\n\
                      \\score { << \\new Staff = \"upper\" \\upper \\new Staff = \"lower\" \\lower >> }";
        let (tree, sites) = analyse(source);
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let anchor = |nth: usize| {
            let offset = source.match_indices("d4").nth(nth).expect("two d4s").0;
            let at = lilycore::span::TextSize::from(u32::try_from(offset).expect("small"));
            Span {
                file: FileId::from_raw(0),
                range: lilycore::span::TextRange::new(at, at).expect("empty range"),
            }
        };
        let in_staff = |staff: &str| GrobId {
            context_path: vec![
                "Voice".to_owned(),
                format!("Staff={staff}"),
                "Score".to_owned(),
            ],
            ..note_head()
        };
        let upper_d = in_staff("upper");
        let source_map: groblens::sourcemap::GrobSourceMap =
            [(upper_d.clone(), anchor(0)), (in_staff("lower"), anchor(1))]
                .into_iter()
                .collect();
        let correlation = CorrelationIndex::build(trees, &sites).with_source_map(Some(&source_map));

        let chain = provenance(ProvenanceInput {
            grob: upper_d,
            property_path: vec!["color".to_owned()],
            grob_record: None,
            builtin_db: db(),
            correlation: &correlation,
            source_map: Some(&source_map),
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        })
        .expect("NoteHead.color is a real property");

        assert_eq!(
            chain.winner, None,
            "NoteHead.color has no default, and nothing here sets it"
        );
        let override_contribution = chain
            .contributions
            .iter()
            .find(|c| c.origin == ContributionOrigin::Override)
            .expect("the override is still reported");
        assert_eq!(
            override_contribution.disposition,
            ContributionDisposition::WrongContext
        );
        assert!(
            override_contribution
                .reason
                .contains("Voice/Staff=lower/Score"),
            "{}",
            override_contribution.reason
        );
    }

    /// An unrecognised grob type is a typed error, not a chain with a silently empty default.
    #[test]
    fn an_unknown_grob_type_is_refused() {
        let (tree, sites) = analyse("{ c4 }");
        let mut trees: HashMap<FileId, &ContextTree> = HashMap::new();
        trees.insert(FileId::from_raw(0), &tree);
        let correlation = CorrelationIndex::build(trees, &sites);

        let grob = GrobId {
            grob_type: "NotARealGrobType".to_owned(),
            ..note_head()
        };

        let result = provenance(ProvenanceInput {
            grob,
            property_path: vec!["color".to_owned()],
            grob_record: None,
            builtin_db: db(),
            correlation: &correlation,
            source_map: None,
            trace_events: &[],
            trace_completeness: TraceCompleteness::Unavailable("no trace in this test".to_owned()),
        });
        assert!(matches!(result, Err(ProvenanceError::UnknownGrobType(_))));
    }
}
