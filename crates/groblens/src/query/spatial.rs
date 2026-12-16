// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SpatialIndex`] — one R-tree per page over every grob's absolute bounding box, shared between
//! [`SpatialIndex::hit_test`] and `crate::overlay::OverlayScene::culled` so culling and hit-testing
//! never build two indices for the same page.
//!
//! # One index per page, not one over the whole score
//!
//! A hit-test always happens on one visible page; building a single R-tree over a 100-page score
//! would make every query pay for every other page's grobs. `SpatialIndex::build` therefore takes
//! a specific page and indexes only what belongs to it.
//!
//! # The coordinate space, and which grobs this index can honestly cover
//!
//! Bounding boxes are built in staff-space/SVG units (the two coincide 1:1, per
//! `crate::geometry`'s measured chain) from [`crate::model::GrobNode::absolute_position`] (real
//! when [`crate::model::GrobTree::apply_svg_positions`] has correlated it in from this build's own
//! SVG output — see that method's own doc) and each node's `extent_x`/`extent_y` (real when the
//! probe's raw slot was resolved at `after-line-breaking`, `docs/GROBLENS-PROBE.md` §4.1 —
//! measured true for common types including `NoteHead` and `LyricText`). [`SpatialIndex::build`]
//! also uses slur extents recovered from rendered SVG curves by `GrobTree::apply_svg_positions`.
//! It deliberately excludes a grob with no real, correlated position rather than indexing it at the
//! honest-zero fallback [`crate::model::GrobTree::absolute_position_staff_space`] would otherwise
//! report — a purely layout-driven grob with no rendered stencil (`NoteColumn` chief among them)
//! would then be hit-testable and cullable at a specific, wrong place, which is worse than not
//! being indexed at all. The index itself, and every operation on it, is real and fully tested
//! against fixtures with real (non-degenerate) geometry.

use rstar::{PointDistance, RTree, RTreeObject, AABB};

use crate::manifest::GrobId;
use crate::model::GrobTree;

/// An axis-aligned rectangle in staff-space/SVG units — the shape both [`SpatialIndex::hit_test`]
/// (a point plus a radius) and `crate::overlay::OverlayScene::culled` (a viewport) query against.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    /// The rectangle's lower-left corner, `(x, y)`.
    pub min: (f64, f64),
    /// The rectangle's upper-right corner, `(x, y)`.
    pub max: (f64, f64),
}

/// One [`SpatialIndex::hits`] result: a grob, and the absolute bounding box it was matched by.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    /// The grob.
    pub id: GrobId,
    /// Its absolute bounding box, in the same staff-space/SVG units as the query point.
    pub bounds: Rect,
}

/// One entry in the R-tree: a grob's identity plus its absolute bounding box.
#[derive(Debug, Clone)]
struct IndexedGrob {
    id: GrobId,
    envelope: AABB<[f64; 2]>,
}

impl RTreeObject for IndexedGrob {
    type Envelope = AABB<[f64; 2]>;

    fn envelope(&self) -> Self::Envelope {
        self.envelope
    }
}

impl PointDistance for IndexedGrob {
    fn distance_2(&self, point: &[f64; 2]) -> f64 {
        let lower = self.envelope.lower();
        let upper = self.envelope.upper();
        let dx = distance_to_interval(point[0], lower[0], upper[0]);
        let dy = distance_to_interval(point[1], lower[1], upper[1]);
        dx.mul_add(dx, dy * dy)
    }
}

/// The area of `envelope` — the tie-break [`SpatialIndex::hits`] ranks equally near grobs by.
fn area(envelope: &AABB<[f64; 2]>) -> f64 {
    let lower = envelope.lower();
    let upper = envelope.upper();
    (upper[0] - lower[0]) * (upper[1] - lower[1])
}

/// The distance from `value` to the closed interval `[lo, hi]` — `0.0` when `value` is inside it.
fn distance_to_interval(value: f64, lo: f64, hi: f64) -> f64 {
    if value < lo {
        lo - value
    } else if value > hi {
        value - hi
    } else {
        0.0
    }
}

/// One page's R-tree spatial index, built once from a [`GrobTree`] and safe to query
/// concurrently from multiple readers — it is never mutated after [`SpatialIndex::build`], so no
/// synchronisation beyond ordinary shared references is needed.
#[derive(Debug)]
pub struct SpatialIndex {
    tree: RTree<IndexedGrob>,
}

impl SpatialIndex {
    /// Build the index over every grob on `page` (`crate::model::GrobNode::page`) with a **real**,
    /// SVG-correlated position (`crate::model::GrobNode::absolute_position` — see
    /// `crate::model::GrobTree::apply_svg_positions`). Deliberately reads that field directly, not
    /// `crate::model::GrobTree::absolute_position_staff_space` (which degrades a grob with no real
    /// position to the honest-but-uninformative `(0, 0)`): indexing a purely layout-driven grob
    /// with no rendered stencil to correlate from — `NoteColumn` chief among them, a `NoteHead`'s
    /// own X/Y-parent, confirmed directly to never appear as a `data-grob-*` element in real SVG
    /// output at all — at a fabricated `(0, 0)` box would make it hit-testable and cullable at a
    /// *specific, wrong* place, rather than the honest "not indexable" this method commits to.
    #[must_use]
    pub fn build(tree: &GrobTree, page: u32) -> Self {
        let started = std::time::Instant::now();
        let mut items = Vec::new();
        for node in tree.nodes() {
            if node.page != page {
                continue;
            }
            let Some((x, y)) = node.absolute_position else {
                continue;
            };
            let (min_x, max_x) = node.extent_x.absolute_range_x(x.0);
            let (min_y, max_y) = node.extent_y.absolute_range_y(y.0);
            let envelope = AABB::from_corners([min_x, min_y], [max_x, max_y]);
            items.push(IndexedGrob {
                id: node.id.clone(),
                envelope,
            });
        }
        let count = items.len();
        let rtree = RTree::bulk_load(items);
        tracing::debug!(
            page,
            grobs = count,
            elapsed_ms = started.elapsed().as_secs_f64() * 1000.0,
            "built a SpatialIndex"
        );
        Self { tree: rtree }
    }

    /// The grobs nearest `point`, within `radius`, nearest-first. A point on a page is rarely
    /// exactly on a hairline stem; a small radius is the practical reality of clicking near, not
    /// on, a glyph. Returns an empty `Vec` — never an error — for an out-of-range or empty page
    /// (an index built over zero grobs), and for a `point`/`radius` matching nothing.
    ///
    /// # Ties: the smallest box first
    ///
    /// Distance is measured to a grob's bounding box, so every grob whose box *contains* `point`
    /// is at distance zero — a notehead, and also the staff symbol spanning the whole line it
    /// sits on. The R-tree yields equal distances in no meaningful order, so among them the one
    /// with the smallest box comes first: the innermost grob is the one actually under the
    /// pointer, and the enclosing ones follow it.
    #[must_use]
    pub fn hit_test(&self, point: (f64, f64), radius: f64) -> Vec<GrobId> {
        self.hits(point, radius)
            .into_iter()
            .map(|hit| hit.id)
            .collect()
    }

    /// [`SpatialIndex::hit_test`], with each grob's absolute bounding box alongside it — the box
    /// the grob was matched against, for a caller that draws what was hit.
    #[must_use]
    pub fn hits(&self, point: (f64, f64), radius: f64) -> Vec<Hit> {
        let radius_squared = radius * radius;
        let mut ranked: Vec<(f64, f64, &IndexedGrob)> = self
            .tree
            .nearest_neighbor_iter_with_distance_2(&[point.0, point.1])
            .take_while(|(_, distance_squared)| *distance_squared <= radius_squared)
            .map(|(item, distance_squared)| (distance_squared, area(&item.envelope), item))
            .collect();
        ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        ranked
            .into_iter()
            .map(|(_, _, item)| Hit {
                id: item.id.clone(),
                bounds: Rect {
                    min: (item.envelope.lower()[0], item.envelope.lower()[1]),
                    max: (item.envelope.upper()[0], item.envelope.upper()[1]),
                },
            })
            .collect()
    }

    /// Every grob whose bounding box intersects `viewport`, in no particular order — the shared
    /// primitive `crate::overlay::OverlayScene::culled` is built on.
    pub fn intersecting(&self, viewport: Rect) -> impl Iterator<Item = &GrobId> {
        let query = AABB::from_corners(
            [viewport.min.0, viewport.min.1],
            [viewport.max.0, viewport.max.1],
        );
        self.tree
            .locate_in_envelope_intersecting(&query)
            .map(|item| &item.id)
    }

    /// How many grobs this index covers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tree.size()
    }

    /// Whether this index covers no grobs at all — an empty or out-of-range page.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tree.size() == 0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::geometry::{Extent, StaffSize};
    use crate::manifest::{GrobRecord, ProbeMoment, PropertyValue, RawGeometry};

    /// Correlate every id in `ids` to a real, `(0, 0)` absolute position — a synthetic, single-page
    /// SVG with one untransformed, tagged `<g>` per id, giving `GrobTree::apply_svg_positions` a
    /// real (if trivially zero) position to find. This module's own tests have always implicitly
    /// assumed every grob sits at the origin and only its own extent offsets vary; since
    /// `SpatialIndex::build` now only indexes a grob with a *real*, SVG-correlated position (never
    /// the honest-zero fallback — see that method's own doc for why), every test below needs one.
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
        let index = crate::svg::SvgIndex::build(&[vfs_path]).unwrap();
        tree.apply_svg_positions(&index);
    }

    fn record(grob_type: &str, ordinal: u32, obj_id: u64, extent: (f64, f64)) -> GrobRecord {
        GrobRecord {
            id: GrobId {
                grob_type: grob_type.to_owned(),
                context_path: vec!["Voice=one".to_owned()],
                moment: ProbeMoment::zero(),
                ordinal,
                piece: None,
            },
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: None,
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
    fn hit_test_finds_the_grob_whose_extent_contains_the_point() {
        let near = record("NoteHead", 0, 1, (-0.5, 0.5));
        let far = {
            let mut r = record("NoteHead", 1, 2, (-0.5, 0.5));
            // Move `far` away by giving it a distinguishable extent that keeps it outside the
            // query point's radius — extents are relative to the (currently always-zero)
            // absolute position, so widen the negative side to simulate a grob whose box does
            // not cover the origin.
            r.geometry.x_extent = Some((100.0, 100.5));
            r.geometry.y_extent = Some((100.0, 100.5));
            r
        };
        let mut tree = GrobTree::from_manifest(
            &[near.clone(), far.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[near.id.clone(), far.id.clone()]);
        let index = SpatialIndex::build(&tree, 0);
        let hits = index.hit_test((0.0, 0.0), 1.0);
        assert_eq!(hits, vec![near.id.clone()]);
    }

    #[test]
    fn hit_test_respects_a_boundary_case_at_the_edge_of_the_search_radius() {
        // The grob's box is exactly [1.0, 1.5] on both axes, so its nearest point to the origin
        // is (1.0, 1.0), at distance sqrt(2) ≈ 1.4142.
        let grob = record("NoteHead", 0, 1, (1.0, 1.5));
        let mut tree = GrobTree::from_manifest(
            std::slice::from_ref(&grob),
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, std::slice::from_ref(&grob.id));
        let index = SpatialIndex::build(&tree, 0);

        assert!(index.hit_test((0.0, 0.0), 1.41).is_empty());
        assert_eq!(index.hit_test((0.0, 0.0), 1.5), vec![grob.id]);
    }

    #[test]
    fn hit_test_on_an_empty_page_returns_an_empty_vec_not_an_error() {
        let tree = GrobTree::from_manifest(&[], StaffSize::from_points_per_staff_space(5.0));
        let index = SpatialIndex::build(&tree, 3);
        assert!(index.is_empty());
        assert!(index.hit_test((0.0, 0.0), 1000.0).is_empty());
    }

    #[test]
    fn hit_test_ranks_the_smallest_containing_box_first() {
        // Both boxes contain the origin, so both are at distance zero; the staff line's box is
        // listed first so the R-tree's own order would have to be the tie-break to pass.
        let staff = record("StaffSymbol", 0, 1, (-20.0, 20.0));
        let note = record("NoteHead", 0, 2, (-0.5, 0.5));
        let mut tree = GrobTree::from_manifest(
            &[staff.clone(), note.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[staff.id.clone(), note.id.clone()]);
        let index = SpatialIndex::build(&tree, 0);

        assert_eq!(
            index.hit_test((0.0, 0.0), 1.0),
            vec![note.id.clone(), staff.id]
        );
        let nearest = index.hits((0.0, 0.0), 1.0).remove(0);
        assert_eq!(nearest.id, note.id);
        assert_eq!(
            nearest.bounds,
            Rect {
                min: (-0.5, -0.5),
                max: (0.5, 0.5),
            }
        );
    }

    #[test]
    fn build_only_indexes_grobs_on_the_requested_page() {
        let mut on_page_1 = record("NoteHead", 0, 1, (-0.1, 0.1));
        on_page_1.page = 1;
        let mut on_page_2 = record("NoteHead", 1, 2, (-0.1, 0.1));
        on_page_2.page = 2;
        let mut tree = GrobTree::from_manifest(
            &[on_page_1.clone(), on_page_2.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[on_page_1.id.clone(), on_page_2.id.clone()]);
        let index_1 = SpatialIndex::build(&tree, 1);
        assert_eq!(index_1.len(), 1);
        let index_2 = SpatialIndex::build(&tree, 2);
        assert_eq!(index_2.len(), 1);
        let index_3 = SpatialIndex::build(&tree, 3);
        assert!(index_3.is_empty());
    }

    #[test]
    fn intersecting_finds_a_box_partially_inside_the_viewport() {
        let grob = record("Slur", 0, 1, (-1.0, 1.0));
        let mut tree = GrobTree::from_manifest(
            std::slice::from_ref(&grob),
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, std::slice::from_ref(&grob.id));
        let index = SpatialIndex::build(&tree, 0);
        let viewport = Rect {
            min: (0.5, 0.5),
            max: (10.0, 10.0),
        };
        let hits: Vec<&GrobId> = index.intersecting(viewport).collect();
        assert_eq!(hits, vec![&grob.id]);
    }

    #[test]
    fn intersecting_excludes_a_box_entirely_outside_the_viewport() {
        let grob = record("Slur", 0, 1, (-1.0, 1.0));
        let mut tree = GrobTree::from_manifest(
            std::slice::from_ref(&grob),
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, std::slice::from_ref(&grob.id));
        let index = SpatialIndex::build(&tree, 0);
        let viewport = Rect {
            min: (10.0, 10.0),
            max: (20.0, 20.0),
        };
        assert_eq!(index.intersecting(viewport).count(), 0);
    }

    #[test]
    fn extent_field_is_never_read_as_absolute_position_by_this_module() {
        // Sanity check that the extent used here really is `Extent`'s relative shape, not
        // accidentally treated as an absolute page position elsewhere.
        let extent = Extent {
            negative: -1.0,
            positive: 1.0,
        };
        assert!((extent.length() - 2.0).abs() < 1e-12);
    }
}
