// SPDX-License-Identifier: MIT OR Apache-2.0

//! Geometric diff between two builds. [`matching`] finds tiered grob correspondence, [`geometry`]
//! states what changed about each, [`policy`] judges the result against a caller-supplied
//! [`policy::DiffPolicy`]. [`diff`] is the public entry point.

pub mod geometry;
pub mod matching;
pub mod policy;

use groblens::manifest::GrobId;

use crate::analysis::{AnalysisCompleteness, AnalysisInput, MissingEvidence};

pub use geometry::{Delta2, GeometricChangeKind, GeometryChange};
pub use matching::{GrobMatch, MatchTier};
pub use policy::{DiffPolicy, PolicyResult};

/// Per-page or per-system counts, for telling local glyph movement apart from a global reflow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Aggregate {
    /// How many [`GeometricChangeKind::Added`].
    pub added: usize,
    /// How many [`GeometricChangeKind::Removed`].
    pub removed: usize,
    /// How many [`GeometricChangeKind::Moved`].
    pub moved: usize,
    /// How many [`GeometricChangeKind::BreakChanged`] — the count of *causes*, not of every grob
    /// that moved as a consequence.
    pub break_changes: usize,
}

/// The full result of comparing two builds.
#[derive(Debug, Clone)]
pub struct GeometryDiff {
    /// Every change found, in a deterministic order.
    pub changes: Vec<GeometryChange>,
    /// Per-page aggregate counts, keyed by the `after` build's page number (or the `before`
    /// build's, for a pure removal).
    pub by_page: std::collections::BTreeMap<u32, Aggregate>,
    /// Whether this diff covers everything it was asked to.
    pub completeness: AnalysisCompleteness,
    /// The policy judgement, when a policy was supplied.
    pub policy_result: PolicyResult,
}

/// Why [`diff`] refused to compare two builds at all.
#[derive(Debug, thiserror::Error)]
pub enum DiffError {
    /// The two builds' staff size differs, making every coordinate incomparable without first
    /// normalising, so the comparison is refused rather than made meaningless.
    #[error(
        "staff size differs between builds ({before:?} vs {after:?} points per staff space); \
         refusing to compare incomparable coordinate spaces"
    )]
    StaffSizeMismatch {
        /// The `before` build's staff size, in points, when known.
        before: Option<f64>,
        /// The `after` build's staff size, in points, when known.
        after: Option<f64>,
    },
}

fn page_of(
    before_tree: &groblens::model::GrobTree,
    after_tree: &groblens::model::GrobTree,
    change: &GeometryChange,
) -> Option<u32> {
    if let Some(id) = &change.after {
        return after_tree.get(id).map(|n| n.page);
    }
    if let Some(id) = &change.before {
        return before_tree.get(id).map(|n| n.page);
    }
    None
}

/// Count, per logical grob (ignoring `piece`), how many pieces existed in each build; emit
/// [`GeometricChangeKind::BreakChanged`] wherever that count differs — line and page reflow,
/// aggregated. This is computed from the raw trees directly rather than from `matches`, since a
/// piece-count change is a property of the *logical* grob, not of any one piece-level pairing.
fn break_changes(
    before_tree: &groblens::model::GrobTree,
    after_tree: &groblens::model::GrobTree,
) -> Vec<GeometryChange> {
    use std::collections::BTreeMap;

    fn logical_counts(tree: &groblens::model::GrobTree) -> BTreeMap<GrobId, usize> {
        let mut counts = BTreeMap::new();
        for node in tree.nodes() {
            let mut key = node.id.clone();
            key.piece = None;
            *counts.entry(key).or_insert(0) += 1;
        }
        counts
    }

    let before_counts = logical_counts(before_tree);
    let after_counts = logical_counts(after_tree);

    let mut out = Vec::new();
    for (key, &before_pieces) in &before_counts {
        let after_pieces = after_counts.get(key).copied().unwrap_or(0);
        if after_pieces != 0 && after_pieces != before_pieces {
            out.push(GeometryChange {
                before: Some(key.clone()),
                after: Some(key.clone()),
                tier: Some(MatchTier::Logical),
                kind: GeometricChangeKind::BreakChanged {
                    before_pieces,
                    after_pieces,
                },
            });
        }
    }
    out
}

/// Compare `before` and `after`, per [`DiffPolicy`].
///
/// # Errors
///
/// [`DiffError::StaffSizeMismatch`] when the two builds used a different staff size — every other
/// difference (page count, staff count, backend) is reported as
/// [`crate::analysis::AnalysisCompleteness::Partial`] on the result rather than refused outright,
/// since a caller may still legitimately want to see, say, added/removed grobs across a page-count
/// change.
pub fn diff(
    before: &AnalysisInput<'_>,
    after: &AnalysisInput<'_>,
    policy: &DiffPolicy,
) -> Result<GeometryDiff, DiffError> {
    let before_size = before.manifest_header.staff_space_points;
    let after_size = after.manifest_header.staff_space_points;
    if let (Some(b), Some(a)) = (before_size, after_size) {
        if (b - a).abs() > f64::EPSILON {
            return Err(DiffError::StaffSizeMismatch {
                before: before_size,
                after: after_size,
            });
        }
    }

    let mut gaps = Vec::new();
    if before_size.is_none() || after_size.is_none() {
        gaps.push(MissingEvidence::new(
            "staff-size",
            "one or both manifests predate the staff-size header field; coordinate comparability \
             was not verified",
        ));
    }

    let matches = matching::match_grobs(before.tree, after.tree);
    let mut changes =
        geometry::geometric_changes(before.tree, after.tree, &matches, policy.tolerance);
    changes.extend(break_changes(before.tree, after.tree));

    changes.sort_by(|a, b| {
        let key = |c: &GeometryChange| {
            (
                c.after.clone().or(c.before.clone()),
                format!("{:?}", c.kind),
            )
        };
        key(a).cmp(&key(b))
    });

    let mut by_page: std::collections::BTreeMap<u32, Aggregate> = std::collections::BTreeMap::new();
    for change in &changes {
        let Some(page) = page_of(before.tree, after.tree, change) else {
            continue;
        };
        let entry = by_page.entry(page).or_default();
        match &change.kind {
            GeometricChangeKind::Added => entry.added += 1,
            GeometricChangeKind::Removed => entry.removed += 1,
            GeometricChangeKind::Moved(_) => entry.moved += 1,
            GeometricChangeKind::BreakChanged { .. } => entry.break_changes += 1,
            _ => {}
        }
    }

    let policy_result = policy::evaluate(&changes, policy);

    Ok(GeometryDiff {
        changes,
        by_page,
        completeness: AnalysisCompleteness::partial_or_complete(gaps),
        policy_result,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{GrobRecord, ManifestHeader, ProbeMoment, PropertyValue, RawGeometry};
    use groblens::model::GrobTree;

    fn header(staff_size: Option<f64>) -> ManifestHeader {
        ManifestHeader {
            format_version: 1,
            lilypond_version: "2.26.0".to_owned(),
            probe_version: "1".to_owned(),
            generated_at: "2026-01-01T00:00:00Z".to_owned(),
            staff_space_points: staff_size,
        }
    }

    fn id(grob_type: &str, ordinal: u32) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece: None,
        }
    }

    fn record(grob_type: &str, ordinal: u32, obj_id: u64, extent: (f64, f64)) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal),
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: Some(extent),
                y_extent: Some(extent),
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
            obj_id,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    fn input<'a>(
        header: &'a ManifestHeader,
        records: &'a [GrobRecord],
        tree: &'a GrobTree,
    ) -> AnalysisInput<'a> {
        AnalysisInput {
            manifest_header: header,
            records,
            tree,
            svg: None,
            source_map: None,
            trace_header: None,
            trace_events: &[],
            correlation: None,
        }
    }

    #[test]
    fn different_staff_sizes_refuse_comparison() {
        let before_header = header(Some(5.0));
        let after_header = header(Some(6.0));
        let before_records = vec![record("NoteHead", 0, 1, (0.0, 1.0))];
        let after_records = vec![record("NoteHead", 0, 1, (0.0, 1.0))];
        let before_tree =
            GrobTree::from_manifest(&before_records, StaffSize::from_points_per_staff_space(5.0));
        let after_tree =
            GrobTree::from_manifest(&after_records, StaffSize::from_points_per_staff_space(6.0));
        let result = diff(
            &input(&before_header, &before_records, &before_tree),
            &input(&after_header, &after_records, &after_tree),
            &DiffPolicy::default(),
        );
        assert!(matches!(result, Err(DiffError::StaffSizeMismatch { .. })));
    }

    #[test]
    fn an_unchanged_build_produces_no_changes() {
        let h = header(Some(5.0));
        let records = vec![record("NoteHead", 0, 1, (0.0, 1.0))];
        let tree = GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0));
        let result = diff(
            &input(&h, &records, &tree),
            &input(&h, &records, &tree),
            &DiffPolicy::default(),
        )
        .unwrap();
        assert!(result.changes.is_empty());
        assert!(result.policy_result.passed());
    }

    #[test]
    fn a_broken_spanner_is_aggregated_as_reflow() {
        let h = header(Some(5.0));
        let before_records = vec![record("Slur", 0, 1, (0.0, 10.0))];
        let mut after_records = before_records.clone();
        after_records[0].id.piece = Some(0);
        after_records.push({
            let mut second = record("Slur", 0, 2, (20.0, 22.0));
            second.id.piece = Some(1);
            second
        });
        let before_tree =
            GrobTree::from_manifest(&before_records, StaffSize::from_points_per_staff_space(5.0));
        let after_tree =
            GrobTree::from_manifest(&after_records, StaffSize::from_points_per_staff_space(5.0));
        let result = diff(
            &input(&h, &before_records, &before_tree),
            &input(&h, &after_records, &after_tree),
            &DiffPolicy::default(),
        )
        .unwrap();
        assert!(result
            .changes
            .iter()
            .any(|c| matches!(c.kind, GeometricChangeKind::BreakChanged { .. })));
    }
}
