// SPDX-License-Identifier: MIT OR Apache-2.0

//! Callback breakpoints, scoped to what can honestly be delivered.
//!
//! # What this actually is
//!
//! A breakpoint here is a **filter over an already-collected trace** (`GrobCreated`/
//! `PropertyObserved` events — the two kinds `crate::trace` can actually produce, per
//! `docs/GROBTRACE.md` §2's own hook matrix), not a live pause inside a running build and not a
//! true mid-callback observation. `docs/GROBTRACE.md` §5 records that observing a callback's own
//! entry/return safely needs either forcing evaluation (proven unsafe) or substituting the stored
//! procedure with a logging wrapper — a technique whose own safety case has not been built. This
//! module makes the identical honest choice for the identical reason: [`BreakpointSnapshot`] always
//! carries [`crate::analysis::AnalysisCompleteness::Unsupported`] for the callback-entry capability
//! specifically, and an optional Scheme predicate is not implemented at all — evaluating one safely
//! needs the same dedicated-process machinery `crate::scheme::process` already provides for
//! interactive expressions, wired into trace collection itself, which is
//! `xtask/src/command/gen_probe_core.scm` (probe) work outside this crate's own scope.

use groblens::manifest::GrobId;

use crate::analysis::AnalysisCompleteness;
use crate::provenance::chain::EvidenceRef;
use crate::trace::{TraceEvent, TraceEventKind};

/// A dedicated-debug-run trace condition: match by grob type, property, and/or context prefix,
/// with an optional hit count. Never a live pause — see the module documentation.
#[derive(Debug, Clone, Default)]
pub struct BreakpointSpec {
    /// Match only this grob type; `None` matches every type.
    pub grob_type: Option<String>,
    /// Match only `PropertyObserved` events naming this property; `None` matches every kind
    /// (including `GrobCreated`).
    pub property: Option<String>,
    /// Match only events whose context path starts with this prefix; `None` matches every
    /// context.
    pub context_prefix: Option<Vec<String>>,
    /// Stop collecting further snapshots once this many matches have been found; `None` collects
    /// every match.
    pub hit_count: Option<u32>,
}

/// One matched trace event, in the order it was hit.
#[derive(Debug, Clone)]
pub struct BreakpointSnapshot {
    /// Which grob the matched event concerns, when the event kind carries one.
    pub grob: Option<GrobId>,
    /// The matched event itself.
    pub event: TraceEvent,
    /// This match's 1-based ordinal among every match this spec found.
    pub hit_number: u32,
    /// Always [`AnalysisCompleteness::Unsupported`] for `"callback-entry"` — see the module
    /// documentation. A snapshot's `event` is real; the capability this type's name evokes
    /// (pausing *inside* a callback) is not something this generation can honestly claim.
    pub completeness: AnalysisCompleteness,
}

fn matches(spec: &BreakpointSpec, event: &TraceEvent) -> bool {
    if let Some(prefix) = &spec.context_prefix {
        if !event.context_path.starts_with(prefix.as_slice()) {
            return false;
        }
    }
    match &event.kind {
        TraceEventKind::GrobCreated { grob_type }
        | TraceEventKind::EngraverAssigned { grob_type, .. } => {
            spec.property.is_none() && spec.grob_type.as_deref().is_none_or(|t| t == grob_type)
        }
        TraceEventKind::PropertyObserved {
            grob_type,
            property,
            ..
        } => {
            spec.grob_type.as_deref().is_none_or(|t| t == grob_type)
                && spec.property.as_deref().is_none_or(|p| p == property)
        }
        TraceEventKind::CallbackEntered { .. } | TraceEventKind::CallbackReturned { .. } => false,
    }
}

/// Evaluate `spec` against `events`, in their own order, stopping at `spec.hit_count` when set.
#[must_use]
pub fn evaluate(spec: &BreakpointSpec, events: &[TraceEvent]) -> Vec<BreakpointSnapshot> {
    let mut hit_number = 0;
    let mut snapshots = Vec::new();
    for event in events {
        if !matches(spec, event) {
            continue;
        }
        hit_number += 1;
        let grob = match &event.kind {
            TraceEventKind::GrobCreated { grob_type }
            | TraceEventKind::EngraverAssigned { grob_type, .. }
            | TraceEventKind::PropertyObserved { grob_type, .. } => {
                event.ordinal.map(|ordinal| GrobId {
                    grob_type: grob_type.clone(),
                    context_path: event.context_path.clone(),
                    moment: crate::provenance::TraceMomentAdapter::trace_to_probe(
                        event.moment.unwrap_or_default(),
                    )
                    .unwrap_or_default(),
                    ordinal,
                    piece: event.piece,
                })
            }
            TraceEventKind::CallbackEntered { .. } | TraceEventKind::CallbackReturned { .. } => {
                None
            }
        };
        snapshots.push(BreakpointSnapshot {
            grob,
            event: event.clone(),
            hit_number,
            completeness: AnalysisCompleteness::Unsupported("callback-entry".to_owned()),
        });
        if spec.hit_count.is_some_and(|max| hit_number >= max) {
            break;
        }
    }
    snapshots
}

/// The evidence a [`BreakpointSnapshot`] carries — a real trace record, cited the same way every
/// other trace-derived evidence in this crate is.
#[must_use]
pub fn evidence_of(snapshot: &BreakpointSnapshot) -> EvidenceRef {
    EvidenceRef::Trace {
        sequence: snapshot.event.sequence,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::trace::{BuildId, EvidenceLocation};

    fn event(sequence: u64, grob_type: &str, property: &str) -> TraceEvent {
        TraceEvent {
            sequence,
            build_id: BuildId::new("test"),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: None,
            ordinal: Some(0),
            piece: None,
            kind: TraceEventKind::PropertyObserved {
                grob_type: grob_type.to_owned(),
                property: property.to_owned(),
                value: None,
                phase: crate::trace::ObservationPhase::Unresolved,
            },
            evidence: EvidenceLocation {
                build_id: BuildId::new("test"),
                sequence,
            },
        }
    }

    #[test]
    fn a_matching_property_is_found_and_marked_unsupported_for_callback_entry() {
        let spec = BreakpointSpec {
            grob_type: Some("NoteHead".to_owned()),
            property: Some("color".to_owned()),
            ..BreakpointSpec::default()
        };
        let events = vec![event(0, "NoteHead", "color"), event(1, "Stem", "color")];
        let snapshots = evaluate(&spec, &events);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(
            snapshots[0].completeness,
            AnalysisCompleteness::Unsupported("callback-entry".to_owned())
        );
    }

    #[test]
    fn hit_count_stops_collection_after_the_configured_number_of_matches() {
        let spec = BreakpointSpec {
            grob_type: Some("NoteHead".to_owned()),
            hit_count: Some(1),
            ..BreakpointSpec::default()
        };
        let events = vec![event(0, "NoteHead", "a"), event(1, "NoteHead", "b")];
        let snapshots = evaluate(&spec, &events);
        assert_eq!(snapshots.len(), 1);
        assert_eq!(snapshots[0].hit_number, 1);
    }

    #[test]
    fn a_context_prefix_restricts_matches() {
        let spec = BreakpointSpec {
            context_prefix: Some(vec!["Voice=other".to_owned()]),
            ..BreakpointSpec::default()
        };
        let events = vec![event(0, "NoteHead", "a")];
        assert!(evaluate(&spec, &events).is_empty());
    }
}
