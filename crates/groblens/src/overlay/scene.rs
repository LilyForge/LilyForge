// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`OverlayScene`] and [`build_primitives`] — one scene per visible page, with viewport culling
//! sharing [`crate::query::SpatialIndex`] rather than building a second one.

use std::collections::BTreeMap;

use crate::manifest::GrobId;
use crate::model::GrobTree;
use crate::overlay::primitive::{Axis, OverlayPrimitive};
use crate::query::{Rect, SpatialIndex};

/// The overlay primitives for one visible page, plus the [`SpatialIndex`] this scene was built with
/// — [`OverlayScene::culled`] queries it, and [`OverlayScene::spatial_index`] hands the same index
/// to a caller that also wants to `hit_test` the same page: one spatial index, never two.
#[derive(Debug)]
pub struct OverlayScene {
    /// Which page this scene renders.
    pub page: u32,
    /// Every primitive on this page.
    pub primitives: Vec<OverlayPrimitive>,
    index: SpatialIndex,
    by_grob: BTreeMap<GrobId, Vec<usize>>,
}

impl OverlayScene {
    /// Build a scene from `primitives` (typically [`build_primitives`]'s output, but any source is
    /// accepted — a scene is just data), reusing `tree`'s own geometry to build the one
    /// [`SpatialIndex`] this scene and any co-located hit-testing share.
    #[must_use]
    pub fn build(tree: &GrobTree, page: u32, primitives: Vec<OverlayPrimitive>) -> Self {
        let index = SpatialIndex::build(tree, page);
        let mut by_grob: BTreeMap<GrobId, Vec<usize>> = BTreeMap::new();
        for (i, primitive) in primitives.iter().enumerate() {
            by_grob.entry(primitive.grob().clone()).or_default().push(i);
        }
        Self {
            page,
            primitives,
            index,
            by_grob,
        }
    }

    /// The spatial index this scene was built with — share this with a caller's own `hit_test`
    /// calls on the same page rather than building a second index.
    #[must_use]
    pub fn spatial_index(&self) -> &SpatialIndex {
        &self.index
    }

    /// Every primitive whose grob's bounding box intersects `viewport` — excludes a primitive
    /// entirely outside it, includes one partially inside it (an intersection test, not a
    /// containment test).
    pub fn culled(&self, viewport: Rect) -> impl Iterator<Item = &OverlayPrimitive> {
        self.index.intersecting(viewport).flat_map(move |id| {
            self.by_grob
                .get(id)
                .into_iter()
                .flatten()
                .map(|&i| &self.primitives[i])
        })
    }
}

/// Build the overlay primitives `tree` can honestly produce for `id`: an [`OverlayPrimitive::ExtentBox`]
/// and [`OverlayPrimitive::ReferencePointMarker`] when `id` has a **real**, SVG-correlated
/// position (`crate::model::GrobNode::absolute_position` — see
/// [`crate::model::GrobTree::apply_svg_positions`]), and an [`OverlayPrimitive::ParentRelationLine`]
/// per axis whose parent *also* has one. [`OverlayPrimitive::SkylineOutline`] and
/// [`OverlayPrimitive::AnchorPoint`] are never produced here — `crate::model::GrobTree` has no
/// skyline or independent-anchor data to build them from honestly (see `crate::geometry::skyline`
/// and `OverlayPrimitive::AnchorPoint`'s own documentation); a caller with skyline or anchor data
/// from elsewhere constructs those variants directly.
///
/// # Never the honest-zero fallback — silence over a misleading line
///
/// Deliberately reads [`crate::model::GrobNode::absolute_position`] directly, not
/// [`crate::model::GrobTree::absolute_position_staff_space`] (which degrades a grob with no real
/// position to `(0, 0)` — the right answer for arithmetic that must return *something*, but the
/// wrong one for a primitive a person will actually look at). A grob with no rendered stencil to
/// correlate from — every purely layout-driven grob a `NoteHead`'s own X/Y-parent is typically set
/// to, `NoteColumn` chief among them, confirmed directly: it never appears as a `data-grob-*`
/// element in real SVG output at all — has no real position, and drawing its box or a line to it
/// at `(0, 0)` would show a *specific, wrong* place rather than the honest "not known" this crate
/// insists on everywhere else. Such a grob (and every `ParentRelationLine` that would have pointed
/// at one) is silently omitted instead — confirmed directly against a real running app: the
/// alternative was every note's parent line converging on the same wrong point at the page corner.
#[must_use]
pub fn build_primitives(tree: &GrobTree, id: &GrobId) -> Vec<OverlayPrimitive> {
    let Some(node) = tree.get(id) else {
        return Vec::new();
    };
    let Some((x, y)) = node.absolute_position else {
        return Vec::new();
    };

    let (min_x, max_x) = node.extent_x.absolute_range_x(x.0);
    let (min_y, max_y) = node.extent_y.absolute_range_y(y.0);
    let mut primitives = vec![
        OverlayPrimitive::ExtentBox {
            grob: id.clone(),
            min: (min_x, min_y),
            max: (max_x, max_y),
        },
        OverlayPrimitive::ReferencePointMarker {
            grob: id.clone(),
            at: (x.0, y.0),
        },
    ];

    if let Some(parent) = &node.x_parent {
        if let Some((px, py)) = tree.get(parent).and_then(|parent| parent.absolute_position) {
            primitives.push(OverlayPrimitive::ParentRelationLine {
                grob: id.clone(),
                axis: Axis::X,
                from: (x.0, y.0),
                to: (px.0, py.0),
            });
        }
    }
    if let Some(parent) = &node.y_parent {
        if let Some((px, py)) = tree.get(parent).and_then(|parent| parent.absolute_position) {
            primitives.push(OverlayPrimitive::ParentRelationLine {
                grob: id.clone(),
                axis: Axis::Y,
                from: (x.0, y.0),
                to: (px.0, py.0),
            });
        }
    }

    primitives
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::geometry::StaffSize;
    use crate::manifest::{GrobRecord, ProbeMoment, PropertyValue, RawGeometry};

    /// Correlate every id in `ids` to a real, `(0, 0)` absolute position — see
    /// `crate::query::spatial::tests::correlate_at_origin`'s own doc for the full reasoning;
    /// `build_primitives` now only produces primitives for a grob (and a parent line only to a
    /// parent) with a *real*, SVG-correlated position, never the honest-zero fallback.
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

    fn record(
        grob_type: &str,
        ordinal: u32,
        obj_id: u64,
        extent: Option<(f64, f64)>,
        x_parent_obj_id: Option<u64>,
    ) -> GrobRecord {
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
                x_extent: extent,
                y_extent: extent,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
            obj_id,
            x_parent_obj_id,
            y_parent_obj_id: x_parent_obj_id,
        }
    }

    #[test]
    fn build_primitives_produces_an_extent_box_and_reference_point_for_a_leaf() {
        let leaf = record("NoteHead", 0, 1, Some((-0.5, 0.5)), None);
        let mut tree = GrobTree::from_manifest(
            std::slice::from_ref(&leaf),
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, std::slice::from_ref(&leaf.id));
        let primitives = build_primitives(&tree, &leaf.id);
        assert!(primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::ExtentBox { .. })));
        assert!(primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::ReferencePointMarker { .. })));
        assert!(!primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::ParentRelationLine { .. })));
    }

    #[test]
    fn build_primitives_adds_a_parent_relation_line_when_the_parent_has_a_real_position() {
        let parent = record("NoteColumn", 0, 1, None, None);
        let child = record("NoteHead", 0, 2, Some((-0.1, 0.1)), Some(1));
        let mut tree = GrobTree::from_manifest(
            &[parent.clone(), child.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[parent.id.clone(), child.id.clone()]);
        let primitives = build_primitives(&tree, &child.id);
        let lines: Vec<&OverlayPrimitive> = primitives
            .iter()
            .filter(|p| matches!(p, OverlayPrimitive::ParentRelationLine { .. }))
            .collect();
        // Both axes resolve to the same parent in this fixture.
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn build_primitives_omits_a_parent_relation_line_when_the_parent_has_no_real_position() {
        // The exact real-world case this guards against: `NoteColumn` (a `NoteHead`'s typical
        // X/Y-parent) has no stencil of its own and is never individually tagged in real SVG
        // output, so it never gets a real, correlated position — confirmed directly against a
        // real build, not assumed (`docs/GROBLENS-PROBE.md` §6.1). Drawing a line to its
        // honest-zero fallback would put every note's parent line at the same, wrong point on the
        // page — silently omitting the line is the honest choice instead.
        let parent = record("NoteColumn", 0, 1, None, None);
        let child = record("NoteHead", 0, 2, Some((-0.1, 0.1)), Some(1));
        let mut tree = GrobTree::from_manifest(
            &[parent.clone(), child.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        // Only the child is correlated — the parent is left with no real position, exactly the
        // real-world `NoteColumn` case.
        correlate_at_origin(&mut tree, std::slice::from_ref(&child.id));
        let primitives = build_primitives(&tree, &child.id);
        assert!(!primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::ParentRelationLine { .. })));
        // The child's own extent box and reference marker are still produced — it has its own
        // real position, unaffected by its parent's missing one.
        assert!(primitives
            .iter()
            .any(|p| matches!(p, OverlayPrimitive::ExtentBox { .. })));
    }

    #[test]
    fn culled_excludes_a_primitive_outside_the_viewport_and_includes_one_partially_inside() {
        let inside = record("NoteHead", 0, 1, Some((-0.5, 0.5)), None);
        let mut outside = record("NoteHead", 1, 2, Some((-0.5, 0.5)), None);
        // Give `outside` a bounding box far from the origin so it lands outside the viewport
        // below; `inside`'s own box straddles the origin (partially inside a viewport starting
        // at (0,0), which is exactly the "partially inside" case this test wants).
        outside.geometry.x_extent = Some((100.0, 100.5));
        outside.geometry.y_extent = Some((100.0, 100.5));

        let mut tree = GrobTree::from_manifest(
            &[inside.clone(), outside.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, &[inside.id.clone(), outside.id.clone()]);
        let mut primitives = build_primitives(&tree, &inside.id);
        primitives.extend(build_primitives(&tree, &outside.id));

        let scene = OverlayScene::build(&tree, 0, primitives);
        let viewport = Rect {
            min: (0.0, 0.0),
            max: (10.0, 10.0),
        };
        let culled: Vec<&GrobId> = scene.culled(viewport).map(OverlayPrimitive::grob).collect();
        assert!(culled.contains(&&inside.id));
        assert!(!culled.contains(&&outside.id));
    }

    #[test]
    fn spatial_index_is_shared_not_rebuilt_for_hit_testing() {
        let leaf = record("NoteHead", 0, 1, Some((-0.5, 0.5)), None);
        let mut tree = GrobTree::from_manifest(
            std::slice::from_ref(&leaf),
            StaffSize::from_points_per_staff_space(5.0),
        );
        correlate_at_origin(&mut tree, std::slice::from_ref(&leaf.id));
        let primitives = build_primitives(&tree, &leaf.id);
        let scene = OverlayScene::build(&tree, 0, primitives);
        let hits = scene.spatial_index().hit_test((0.0, 0.0), 1.0);
        assert_eq!(hits, vec![leaf.id]);
    }
}
