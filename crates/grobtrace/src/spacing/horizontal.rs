// SPDX-License-Identifier: MIT OR Apache-2.0

//! Horizontal spacing analysis over paper columns — [`SpacingAnalysis`]. Built entirely from
//! `groblens::model::GrobTree` (column identity, position, extent, attached grobs); no probe
//! change, per [`super::collect`]'s module documentation.
//!
//! # Honest limits
//!
//! "Actual distance" between columns is `origin + midpoint(extent)`, mirroring
//! `crate::collision::skyline`'s own `origin + extent` composition. `GrobTree::absolute_position_staff_space`
//! (`origin`) remains a placeholder — always zero for every grob, `docs/GROBLENS-PROBE.md` §4.2 —
//! but `extent_x` is real for many column-bearing grob types, a non-forcing read measured
//! byte-identical across the full fixture corpus (§4.1). So today's "actual distance" is a real
//! extent-derived signal composed against a shared, uninformative offset — real relative shape,
//! not yet a fully accurate absolute placement — which this module reports through
//! [`crate::analysis::AnalysisCompleteness::Partial`], never as an unqualified, fully-trustworthy
//! number. Ideal/minimum distance, spring/rod constraints and stretch/compression ratios are not
//! grob properties at all and have no observation point yet — these are always
//! [`crate::analysis::AnalysisCompleteness::Unsupported`].

use groblens::manifest::GrobId;
use groblens::model::GrobTree;

use crate::analysis::{AnalysisCompleteness, AnalysisInput, MissingEvidence};

/// Whether a paper column groups musical items or breakable (prefatory/structural) ones —
/// `docs/GLOSSARY.md`'s `paper column`/`non-musical column` entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColumnKind {
    /// Groups musical items — noteheads, stems, dots, accidentals.
    Musical,
    /// Groups breakable items — clefs, bar lines, time signatures, key signatures.
    NonMusical,
}

/// One paper column's spacing facts.
#[derive(Debug, Clone)]
pub struct ColumnSpacing {
    /// This column's identity.
    pub column: GrobId,
    /// Musical or non-musical.
    pub kind: ColumnKind,
    /// The actual distance to the next column in this system, in staff spaces — `None` for the
    /// last column, or when either column's absolute position could not be resolved.
    pub actual_distance: Option<f64>,
    /// Ideal (spring rest-length) distance to the next column — always `None` today; see the
    /// module documentation.
    pub ideal_distance: Option<f64>,
    /// Minimum (rod) distance to the next column — always `None` today; see the module
    /// documentation.
    pub minimum_distance: Option<f64>,
    /// Grobs attached to this column (its X-axis children) — the objects whose crowding this
    /// column's spacing actually governs.
    pub attached: Vec<GrobId>,
}

/// A system classified as compressed, balanced, loose, or unknown — `Unknown` whenever the
/// classification would require ideal-distance data this module does not have (today, always).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpacingClassification {
    /// Every measured ratio is below the documented compressed threshold.
    Compressed,
    /// Every measured ratio is within the documented balanced band.
    Balanced,
    /// Every measured ratio is above the documented loose threshold.
    Loose,
    /// Classification requires data this module does not have — never guessed from actual distance
    /// or page width alone.
    Unknown,
}

/// One system's full horizontal spacing analysis.
#[derive(Debug, Clone)]
pub struct SpacingAnalysis {
    /// Which system this analysis covers, when known.
    pub system: Option<u32>,
    /// Every column in this system, in moment order.
    pub columns: Vec<ColumnSpacing>,
    /// The system-wide classification.
    pub classification: SpacingClassification,
    /// Whether this analysis is known-complete.
    pub completeness: AnalysisCompleteness,
}

use super::SpacingError;

fn column_kind(grob_type: &str) -> Option<ColumnKind> {
    match grob_type {
        "PaperColumn" => Some(ColumnKind::Musical),
        "NonMusicalPaperColumn" => Some(ColumnKind::NonMusical),
        _ => None,
    }
}

/// Horizontal spacing for every paper column in `system` (or, when `None`, every column in the
/// tree, in one combined ordered list — a caller wanting genuinely separate per-system results
/// should call this once per known system value).
///
/// # Errors
///
/// [`SpacingError::Inconsistent`] per [`AnalysisInput::check_consistency`].
pub fn horizontal_spacing(
    input: &AnalysisInput<'_>,
    system: Option<u32>,
) -> Result<SpacingAnalysis, SpacingError> {
    input.check_consistency()?;

    let mut columns: Vec<&groblens::model::GrobNode> = input
        .tree
        .nodes()
        .filter(|node| column_kind(&node.id.grob_type).is_some())
        .filter(|node| system.is_none_or(|s| node.system == Some(s)))
        .collect();
    columns.sort_by_key(|node| node.id.moment);

    let mut gaps = Vec::new();
    let mut entries = Vec::with_capacity(columns.len());
    let mut any_real_distance = false;

    for (index, node) in columns.iter().enumerate() {
        let Some(kind) = column_kind(&node.id.grob_type) else {
            continue; // structurally unreachable: `columns` was already filtered to this.
        };
        let attached = tree_children(input.tree, &node.id);
        // A column's own position marker: absolute origin (per `GrobTree::absolute_position_staff_space`
        // — always zero today, see the module documentation) plus the midpoint of its own
        // X-extent, mirroring `crate::collision::skyline`'s identical `origin + extent` shape —
        // real arithmetic, ready to become informative the moment a probe generation supplies a
        // real origin, with no change to this function.
        let position = |id: &GrobId| -> Option<f64> {
            let origin = input.tree.absolute_position_staff_space(id)?;
            let extent = input.tree.get(id)?.extent_x;
            Some(origin.0 .0 + f64::midpoint(extent.negative, extent.positive))
        };
        let actual_distance = columns
            .get(index + 1)
            .and_then(|next| Some(position(&next.id)? - position(&node.id)?));
        if actual_distance.is_some_and(|d| d.abs() > f64::EPSILON) {
            any_real_distance = true;
        }
        entries.push(ColumnSpacing {
            column: node.id.clone(),
            kind,
            actual_distance,
            ideal_distance: None,
            minimum_distance: None,
            attached,
        });
    }

    if !entries.is_empty() && !any_real_distance {
        gaps.push(MissingEvidence::new(
            "grob-extent",
            "every column's extent resolved to the same placeholder value; see \
             docs/GROBLENS-PROBE.md §4.1 — actual distances here cannot be trusted as real \
             geometry",
        ));
    }
    if !entries.is_empty() {
        gaps.push(MissingEvidence::new(
            "absolute-position",
            "every grob's absolute position is a placeholder (always the origin) in this probe \
             generation; see docs/GROBLENS-PROBE.md §4.2 — actual distance is composed from real \
             extent against a shared, uninformative offset, not yet a fully accurate placement",
        ));
        gaps.push(MissingEvidence::new(
            "spring-rod",
            "ideal/minimum column distance is not a grob property and has no observation point \
             in this probe generation",
        ));
    }

    Ok(SpacingAnalysis {
        system,
        columns: entries,
        classification: SpacingClassification::Unknown,
        completeness: AnalysisCompleteness::partial_or_complete(gaps),
    })
}

fn tree_children(tree: &GrobTree, id: &GrobId) -> Vec<GrobId> {
    tree.children_x(id).to_vec()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{
        GrobRecord, ManifestHeader, ProbeMoment, PropertyValue, Rational, RawGeometry,
    };

    fn moment(main: i64) -> ProbeMoment {
        ProbeMoment {
            main: Rational::from_integer(main),
            grace: Rational::from_integer(0),
        }
    }

    fn column(grob_type: &str, main: i64, obj_id: u64, x: f64) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: grob_type.to_owned(),
                context_path: vec!["Score".to_owned()],
                moment: moment(main),
                ordinal: 0,
                piece: None,
            },
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: Some((x, x)),
                y_extent: Some((0.0, 0.0)),
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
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

    #[test]
    fn columns_are_ordered_by_moment_and_report_real_actual_distance() {
        let records = vec![
            column("NonMusicalPaperColumn", 0, 1, 0.0),
            column("PaperColumn", 1, 2, 4.0),
            column("PaperColumn", 2, 3, 9.0),
        ];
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
        let analysis = horizontal_spacing(&input, Some(0)).unwrap();
        assert_eq!(analysis.columns.len(), 3);
        assert_eq!(analysis.columns[0].kind, ColumnKind::NonMusical);
        assert!((analysis.columns[0].actual_distance.unwrap() - 4.0).abs() < 1e-9);
        assert!((analysis.columns[1].actual_distance.unwrap() - 5.0).abs() < 1e-9);
        assert!(
            analysis.columns[2].actual_distance.is_none(),
            "last column has no next"
        );
    }

    #[test]
    fn a_system_filter_excludes_columns_from_other_systems() {
        let mut other = column("PaperColumn", 5, 4, 100.0);
        other.system = Some(1);
        let records = vec![column("PaperColumn", 0, 1, 0.0), other];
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
        let analysis = horizontal_spacing(&input, Some(0)).unwrap();
        assert_eq!(analysis.columns.len(), 1);
    }
}
