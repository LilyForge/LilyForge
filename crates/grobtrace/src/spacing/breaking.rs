// SPDX-License-Identifier: MIT OR Apache-2.0

//! Line- and page-breaking analysis over non-musical paper columns — [`BreakAnalysis`].
//! Permission/penalty come from real trace-observed grob properties (see [`super::collect`]);
//! "selected" comes from `groblens::manifest::GrobRecord::system` (a real, populated field) for
//! line breaks, and is honestly [`crate::analysis::AnalysisCompleteness::Unsupported`] for page
//! breaks, since `GrobRecord::page` is always `0` in this generation of the probe (that field's own
//! documentation) — real page assignment needs `groblens::svg::SvgIndex`, which this module does
//! not require its caller to supply, so page-break selection cannot be derived here without it.
//!
//! Feasibility and every candidate/global cost component are not observable at all in this probe
//! generation (they are internal to LilyPond's spacing/breaking engine, never a grob property) —
//! always [`crate::analysis::AnalysisCompleteness::Unsupported`]: an explanation built on this data
//! may explain constraints, but never claims why one feasible global solution beat another.

use groblens::manifest::GrobId;

use crate::analysis::{AnalysisCompleteness, AnalysisInput, MissingEvidence};
use crate::provenance::chain::EvidenceRef;
use crate::trace::{ObservationPhase, PropertyValue, TraceEvent, TraceEventKind};

/// Line or page breaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BreakScope {
    /// Line breaking: `line-break-permission`/`line-break-penalty`, selection via system
    /// transition.
    Line,
    /// Page breaking: `page-break-permission`/`page-break-penalty`; selection is always
    /// [`AnalysisCompleteness::Unsupported`] today (see the module documentation).
    Page,
}

/// One observed non-musical-column break candidate.
#[derive(Debug, Clone)]
pub struct BreakCandidate {
    /// The candidate column.
    pub column: GrobId,
    /// The observed permission symbol (`"allow"`, `"force"`, `"forbid"`, ...), when the trace
    /// carried one, resolved.
    pub permission: Option<String>,
    /// The observed penalty, when the trace carried one, resolved.
    pub penalty: Option<f64>,
    /// Whether this column was actually selected as a break — see the module documentation for
    /// the scope-dependent availability of this fact.
    pub selected: Option<bool>,
    /// Evidence for every non-`None` field above.
    pub evidence: Vec<EvidenceRef>,
}

/// The result of analysing every non-musical column's break candidacy in one scope.
#[derive(Debug, Clone)]
pub struct BreakAnalysis {
    /// Line or page.
    pub scope: BreakScope,
    /// The page-breaking algorithm name — always `None`; not observable (see the module
    /// documentation).
    pub algorithm: Option<String>,
    /// Every candidate, in moment order.
    pub candidates: Vec<BreakCandidate>,
    /// Whether this analysis is known-complete.
    pub completeness: AnalysisCompleteness,
}

fn property_names(scope: BreakScope) -> (&'static str, &'static str) {
    match scope {
        BreakScope::Line => ("line-break-permission", "line-break-penalty"),
        BreakScope::Page => ("page-break-permission", "page-break-penalty"),
    }
}

fn resolved_value(
    value: Option<&PropertyValue>,
    phase: ObservationPhase,
) -> Option<&PropertyValue> {
    (phase == ObservationPhase::Resolved)
        .then_some(value)
        .flatten()
}

/// Search `trace_events` for `node`'s own `permission_name`/`penalty_name` observations, returning
/// the resolved permission symbol, the resolved penalty number, and the trace evidence for
/// whichever of the two were actually found.
fn observed_permission_and_penalty(
    trace_events: &[TraceEvent],
    node: &groblens::model::GrobNode,
    permission_name: &str,
    penalty_name: &str,
) -> (Option<String>, Option<f64>, Vec<EvidenceRef>) {
    let mut permission = None;
    let mut penalty = None;
    let mut evidence = Vec::new();

    for event in trace_events {
        let TraceEventKind::PropertyObserved {
            grob_type,
            property,
            value,
            phase,
        } = &event.kind
        else {
            continue;
        };
        if grob_type != "NonMusicalPaperColumn" {
            continue;
        }
        let event_moment = event
            .moment
            .and_then(|m| crate::provenance::TraceMomentAdapter::trace_to_probe(m).ok());
        if event.context_path != node.id.context_path
            || event_moment != Some(node.id.moment)
            || event.ordinal != Some(node.id.ordinal)
            || event.piece != node.id.piece
        {
            continue;
        }
        if property == permission_name {
            if let Some(PropertyValue::Symbol(symbol)) = resolved_value(value.as_ref(), *phase) {
                permission = Some(symbol.clone());
                evidence.push(EvidenceRef::Trace {
                    sequence: event.sequence,
                });
            }
        } else if property == penalty_name {
            if let Some(PropertyValue::Number(number)) = resolved_value(value.as_ref(), *phase) {
                penalty = Some(*number);
                evidence.push(EvidenceRef::Trace {
                    sequence: event.sequence,
                });
            }
        }
    }

    (permission, penalty, evidence)
}

/// Analyse every observed `NonMusicalPaperColumn` for `scope`, in `input.tree` (identity/moment/
/// system) joined with `input.trace_events` (permission/penalty values, via
/// [`super::collect::break_property_filter`]'s collection).
///
/// # Errors
///
/// [`crate::spacing::SpacingError::Inconsistent`] per [`AnalysisInput::check_consistency`].
pub fn break_analysis(
    input: &AnalysisInput<'_>,
    scope: BreakScope,
) -> Result<BreakAnalysis, super::SpacingError> {
    input.check_consistency()?;

    let (permission_name, penalty_name) = property_names(scope);

    let mut columns: Vec<&groblens::model::GrobNode> = input
        .tree
        .nodes()
        .filter(|node| node.id.grob_type == "NonMusicalPaperColumn")
        .collect();
    columns.sort_by_key(|node| node.id.moment);

    let mut candidates = Vec::with_capacity(columns.len());
    let mut any_permission_or_penalty = false;

    for (index, node) in columns.iter().enumerate() {
        let (permission, penalty, mut evidence) = observed_permission_and_penalty(
            input.trace_events,
            node,
            permission_name,
            penalty_name,
        );
        any_permission_or_penalty |= permission.is_some() || penalty.is_some();

        let selected = match scope {
            BreakScope::Line => {
                let next_system = columns.get(index + 1).map(|n| n.system);
                Some(next_system.is_some_and(|s| s != node.system))
            }
            BreakScope::Page => None, // `GrobRecord::page` is a placeholder today; see module docs.
        };
        if selected.is_some() {
            evidence.push(EvidenceRef::Geometry {
                grob: node.id.clone(),
                field: "system".to_owned(),
            });
        }

        candidates.push(BreakCandidate {
            column: node.id.clone(),
            permission,
            penalty,
            selected,
            evidence,
        });
    }

    let mut gaps = Vec::new();
    if !candidates.is_empty() && !any_permission_or_penalty {
        gaps.push(MissingEvidence::new(
            "break-permission",
            "no trace events observed line/page-break permission or penalty for these columns; \
             collect with crate::spacing::collect::break_property_filter",
        ));
    }
    if !candidates.is_empty() {
        gaps.push(MissingEvidence::new(
            "break-candidate-cost",
            "page-breaking's global candidate-cost components are internal to the engine and are \
             not observable through any grob property",
        ));
    }
    if scope == BreakScope::Page && !candidates.is_empty() {
        gaps.push(MissingEvidence::new(
            "page-assignment",
            "groblens::manifest::GrobRecord::page is always 0 in this probe generation; real page \
             selection needs groblens::svg::SvgIndex, not supplied to this analysis",
        ));
    }

    Ok(BreakAnalysis {
        scope,
        algorithm: None,
        candidates,
        completeness: AnalysisCompleteness::partial_or_complete(gaps),
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{
        GrobRecord, ManifestHeader, ProbeMoment, PropertyValue as ManifestPropertyValue, Rational,
        RawGeometry,
    };
    use groblens::model::GrobTree;

    use crate::trace::{BuildId, EvidenceLocation, TraceMoment};

    fn moment(main: i64) -> ProbeMoment {
        ProbeMoment {
            main: Rational::from_integer(main),
            grace: Rational::from_integer(0),
        }
    }

    fn column(main: i64, obj_id: u64, system: u32) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: "NonMusicalPaperColumn".to_owned(),
                context_path: vec!["Score".to_owned()],
                moment: moment(main),
                ordinal: 0,
                piece: None,
            },
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: Some(system),
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, ManifestPropertyValue)>::new(),
            obj_id,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    fn header() -> ManifestHeader {
        ManifestHeader {
            format_version: 1,
            lilypond_version: "2.26.0".to_owned(),
            probe_version: "1".to_owned(),
            generated_at: "2026-01-01T00:00:00Z".to_owned(),
            staff_space_points: Some(5.0),
        }
    }

    fn permission_event(sequence: u64, main: i64, symbol: &str) -> TraceEvent {
        TraceEvent {
            sequence,
            build_id: BuildId::new("test"),
            context_path: vec!["Score".to_owned()],
            moment: Some(TraceMoment {
                main: Rational::from_integer(main),
                grace: Rational::from_integer(0),
            }),
            ordinal: Some(0),
            piece: None,
            kind: TraceEventKind::PropertyObserved {
                grob_type: "NonMusicalPaperColumn".to_owned(),
                property: "line-break-permission".to_owned(),
                value: Some(PropertyValue::Symbol(symbol.to_owned())),
                phase: ObservationPhase::Resolved,
            },
            evidence: EvidenceLocation {
                build_id: BuildId::new("test"),
                sequence,
            },
        }
    }

    #[test]
    fn a_system_transition_between_columns_marks_the_later_one_selected() {
        let records = vec![column(0, 1, 0), column(1, 2, 1)];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        let header = header();
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        };
        let analysis = break_analysis(&input, BreakScope::Line).unwrap();
        assert_eq!(analysis.candidates.len(), 2);
        assert_eq!(
            analysis.candidates[0].selected,
            Some(true),
            "the first ends a system"
        );
        assert_eq!(
            analysis.candidates[1].selected,
            Some(false),
            "the last has no next system"
        );
    }

    #[test]
    fn a_permission_observed_via_trace_is_attached_to_its_column_with_evidence() {
        let records = vec![column(0, 1, 0)];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        let header = header();
        let events = vec![permission_event(0, 0, "force")];
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &events,
            correlation: None,
        };
        let analysis = break_analysis(&input, BreakScope::Line).unwrap();
        assert_eq!(analysis.candidates[0].permission.as_deref(), Some("force"));
        assert!(!analysis.candidates[0].evidence.is_empty());
    }

    #[test]
    fn page_scope_never_claims_a_selected_break() {
        let records = vec![column(0, 1, 0)];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        let header = header();
        let input = AnalysisInput {
            manifest_header: &header,
            records: &records,
            tree: &tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        };
        let analysis = break_analysis(&input, BreakScope::Page).unwrap();
        assert_eq!(analysis.candidates[0].selected, None);
        assert!(matches!(
            analysis.completeness,
            AnalysisCompleteness::Partial(_)
        ));
    }
}
