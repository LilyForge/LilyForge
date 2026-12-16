// SPDX-License-Identifier: MIT OR Apache-2.0

//! The spatial broad phase — candidate logical-grob pairs per page, via
//! `groblens::query::SpatialIndex`, never an all-pairs scan.

use std::collections::BTreeSet;

use groblens::manifest::GrobId;
use groblens::model::GrobTree;
use groblens::query::{Rect, SpatialIndex};

/// Every logical grob on `page`, deduplicated by [`GrobId::same_logical_grob`] down to one
/// representative id per logical grob — broken-spanner pieces collapse to their logical identity
/// here; [`super::skyline::ObjectProfile::build`] is what re-expands a logical id back into every
/// piece for the actual geometric test.
fn logical_grobs_on_page(tree: &GrobTree, page: u32) -> Vec<GrobId> {
    let mut seen: BTreeSet<GrobId> = BTreeSet::new();
    let mut logical = Vec::new();
    for node in tree.nodes() {
        if node.page != page {
            continue;
        }
        let mut key = node.id.clone();
        key.piece = None;
        if seen.insert(key) {
            logical.push(node.id.clone());
        }
    }
    logical
}

/// Candidate unordered pairs of logical grobs on `page` that might collide, found via
/// `SpatialIndex::intersecting` against each grob's own (possibly padded) bounding box —
/// `O(n log n)`-ish rather than `O(n^2)`: never an all-pairs scan. `padding` widens each query box
/// by this many staff spaces on every side, so near-misses within
/// [`super::CollisionOptions::proximity_threshold`] are not silently excluded from candidacy.
///
/// Only ever considers a grob with a **real**, SVG-correlated position
/// (`groblens::model::GrobNode::absolute_position` — see
/// `groblens::model::GrobTree::apply_svg_positions`), matching `SpatialIndex::build`'s own
/// requirement exactly: a collision check against the honest-zero fallback position every
/// uncorrelated grob would otherwise share is not a real check at all, since every such grob would
/// appear to sit at the identical point regardless of where it is actually engraved.
#[must_use]
pub fn candidates_for_page(tree: &GrobTree, page: u32, padding: f64) -> Vec<(GrobId, GrobId)> {
    let index = SpatialIndex::build(tree, page);
    if index.is_empty() {
        return Vec::new();
    }

    let logical = logical_grobs_on_page(tree, page);
    let mut pairs: BTreeSet<(GrobId, GrobId)> = BTreeSet::new();

    for id in &logical {
        let Some(node) = tree.get(id) else { continue };
        let Some((x, y)) = node.absolute_position else {
            continue;
        };
        let (min_x, max_x) = node.extent_x.absolute_range_x(x.0);
        let (min_y, max_y) = node.extent_y.absolute_range_y(y.0);
        let viewport = Rect {
            min: (min_x - padding, min_y - padding),
            max: (max_x + padding, max_y + padding),
        };
        for other in index.intersecting(viewport) {
            if other.same_logical_grob(id) {
                continue;
            }
            let mut a = id.clone();
            a.piece = None;
            let mut b = other.clone();
            b.piece = None;
            if a == b {
                continue;
            }
            let pair = if a < b { (a, b) } else { (b, a) };
            pairs.insert(pair);
        }
    }

    pairs.into_iter().collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{GrobRecord, ProbeMoment, PropertyValue, RawGeometry};

    /// Correlate every id in `ids` to a real, `(0, 0)` absolute position — `SpatialIndex::build`
    /// and `candidates_for_page` now only consider a grob with a *real*, SVG-correlated position
    /// (never the honest-zero fallback `GrobTree::absolute_position_staff_space` would otherwise
    /// report), matching `crate::query::spatial::tests::correlate_at_origin`'s own doc in
    /// `groblens` for the full reasoning. This module's own tests have always implicitly assumed
    /// every grob sits at the origin and only its own extent offsets vary.
    fn correlate_at_origin(tree: &mut GrobTree, ids: &[GrobId]) {
        use std::fmt::Write as _;
        let dir = tempfile::tempdir().unwrap();
        let mut body = String::new();
        for id in ids {
            write!(
                body,
                "<g data-grob-type=\"{}\" data-grob-ctx=\"{}\" data-grob-moment=\"{}\" \
                 data-grob-ordinal=\"{}\" data-grob-piece=\"{}\"><path d=\"M0 0\"/></g>",
                id.grob_type,
                id.context_path_joined(),
                id.moment,
                id.ordinal,
                id.piece.map_or_else(|| "-".to_owned(), |p| p.to_string()),
            )
            .unwrap();
        }
        let path = dir.path().join("score.svg");
        std::fs::write(
            &path,
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>"),
        )
        .unwrap();
        let vfs_path =
            lilycore::vfs::VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap();
        let index = groblens::svg::SvgIndex::build(&[vfs_path]).unwrap();
        tree.apply_svg_positions(&index);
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

    #[test]
    fn two_overlapping_boxes_become_one_candidate_pair() {
        let a = record("NoteHead", 0, 1, (-0.5, 0.5));
        let b = record("Fingering", 0, 2, (0.0, 1.0));
        let mut tree = GrobTree::from_manifest(
            &[a.clone(), b.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[a.id.clone(), b.id.clone()]);
        let pairs = candidates_for_page(&tree, 0, 0.0);
        assert_eq!(pairs.len(), 1);
        assert!(pairs[0] == (a.id.clone(), b.id.clone()) || pairs[0] == (b.id, a.id));
    }

    #[test]
    fn two_far_apart_boxes_produce_no_candidate() {
        let a = record("NoteHead", 0, 1, (-0.1, 0.1));
        let mut far = record("Fingering", 1, 2, (-0.1, 0.1));
        far.geometry.x_extent = Some((1000.0, 1000.2));
        far.geometry.y_extent = Some((1000.0, 1000.2));
        let mut tree = GrobTree::from_manifest(
            &[a.clone(), far.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[a.id.clone(), far.id.clone()]);
        assert!(candidates_for_page(&tree, 0, 0.0).is_empty());
    }

    #[test]
    fn padding_widens_candidacy_for_near_miss_proximity_checks() {
        let a = record("NoteHead", 0, 1, (0.0, 1.0));
        let b = record("Fingering", 0, 2, (1.2, 2.0));
        let mut tree = GrobTree::from_manifest(
            &[a.clone(), b.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[a.id.clone(), b.id.clone()]);
        assert!(
            candidates_for_page(&tree, 0, 0.0).is_empty(),
            "not touching"
        );
        assert_eq!(
            candidates_for_page(&tree, 0, 0.5).len(),
            1,
            "padding closes the gap"
        );
    }

    #[test]
    fn broken_spanner_pieces_do_not_candidate_against_each_other() {
        let mut piece0 = record("Slur", 0, 1, (0.0, 1.0));
        piece0.id.piece = Some(0);
        let mut piece1 = record("Slur", 0, 2, (0.0, 1.0));
        piece1.id.piece = Some(1);
        let mut tree = GrobTree::from_manifest(
            &[piece0.clone(), piece1.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[piece0.id.clone(), piece1.id.clone()]);
        assert!(candidates_for_page(&tree, 0, 0.0).is_empty());
    }
}
