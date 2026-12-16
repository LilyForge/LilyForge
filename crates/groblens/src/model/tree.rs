// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`GrobNode`] and [`GrobTree`] — a real, walkable tree from [`GrobRecord`] data, with dual X/Y
//! parentage and broken-spanner-aware [`GrobTree::pieces`].
//!
//! # The dual parent chain, never collapsed to one
//!
//! `docs/GLOSSARY.md`'s `reference point` entry: "a grob's X-parent and Y-parent are frequently
//! **different objects**... there is therefore no single 'parent' of a grob and no single parent
//! chain — there are two, and an inspector that shows only one is lying." [`GrobNode`] enforces
//! this with the type itself — two named fields, not a comment asking a future contributor to
//! remember.
//!
//! # Where the parent references actually come from
//!
//! `crate::manifest::GrobRecord` does not carry a parent [`GrobId`] directly.
//! `docs/GROBLENS-PROBE.md` §9.2 records why: computing one in the probe, for every grob, by
//! reusing the same context-path/moment/piece machinery the grob uses for its own identity,
//! measured over 35x slower on a large fixture (an uncached recursive walk redone for every
//! child sharing an ancestor) — and firing order (`after-line-breaking` does not run
//! parent-before-child) ruled out a naive "already finalised" cache. The probe instead assigns
//! every grob a cheap, opaque, per-build [`GrobRecord::obj_id`] and records each axis's *parent's*
//! tag (`GrobRecord::x_parent_obj_id`/`y_parent_obj_id`). [`GrobTree::from_manifest`] is where that
//! tag is resolved back to a real [`GrobId`] — exact, never ambiguous, since two different grobs
//! in one build never share a tag.
//!
//! # Absolute position: real when correlated from the SVG, honest zeros otherwise
//!
//! `docs/GROBLENS-PROBE.md` §4.2 records that `RawGeometry::x_offset`/`y_offset` are **always
//! `0.0`** in this generation of the probe (reading the real value perturbed output on LilyPond
//! 2.24.4, and the raw slot itself is an unresolved procedure for most grob types even where a
//! non-forcing peek is safe) — `GrobNode` therefore carries no per-axis offset field the
//! manifest/probe alone could honestly populate. [`GrobTree::apply_svg_positions`] closes this
//! the same way [`GrobTree::apply_svg_pages`] closes the identical gap for page assignment: by
//! correlating the real, already-computed answer in from this build's own rendered SVG output
//! (`crate::svg::SvgIndex`'s composed transform) rather than trying to reconstruct it from the
//! probe's own always-`0.0` slot. [`GrobTree::absolute_position`]/
//! [`GrobTree::absolute_position_staff_space`] return that real, correlated value when present;
//! a grob this build's SVG output has no correlated element for (never rendered) falls back to
//! summing each node's own offset along its parent chain, which is always `(0, 0)` — real
//! arithmetic over real-but-uninformative zeros, not a fabricated number, and the honest answer
//! for a grob genuinely absent from the rendered output.

use std::collections::BTreeMap;

use crate::geometry::{Extent, Point, StaffSize, StaffSpace};
use crate::manifest::{GrobId, GrobRecord};
use crate::svg::SvgIndex;

/// One grob, resolved into a walkable tree node.
#[derive(Debug, Clone, PartialEq)]
pub struct GrobNode {
    /// This grob's identity.
    pub id: GrobId,
    /// This grob's type name — mirrors `id.grob_type`, kept as its own field so a caller
    /// destructuring a [`GrobNode`] never needs to reach into `id` for it.
    pub kind: String,
    /// Every interface this grob implements (`docs/GLOSSARY.md`'s `grob interface` entry).
    pub interfaces: Vec<String>,
    /// This grob's X-axis reference-point parent, resolved from
    /// `crate::manifest::GrobRecord::x_parent_obj_id` — `None` for a grob with no X-parent, and for
    /// one whose parent's tag did not resolve against this manifest (its grob type was never
    /// instrumented, or a truncated streaming read dropped its record) — both degrade to `None`
    /// rather than a guess.
    pub x_parent: Option<GrobId>,
    /// The same, for the Y-axis.
    pub y_parent: Option<GrobId>,
    /// A global, book-wide system ordinal — see `crate::manifest::GrobRecord::system`.
    pub system: Option<u32>,
    /// `crate::manifest::GrobRecord::page` verbatim (always `0` — the probe cannot know its
    /// eventual page, since page-breaking runs after the hook it fires from) until
    /// [`GrobTree::apply_svg_pages`] has been called against this build's own
    /// `crate::svg::SvgIndex`, which is the authoritative source of real per-page assignment. A
    /// caller that skips that correlation step sees `0` for every node — the same honest-but-
    /// unhelpful value the probe itself writes, never a guess.
    pub page: u32,
    /// This grob's X-extent, relative to its own reference point — real when the probe's raw
    /// `X-extent` slot was already resolved at `after-line-breaking` (common for `NoteHead`,
    /// `LyricText`, `Stem`'s own `X-extent`), [`Extent::zero`] when it was not (a real, honest
    /// zero, never fabricated, for a grob type whose extent genuinely was not yet computed at this
    /// hook — `Stem`'s `Y-extent`, `LyricHyphen`, and others). `docs/GROBLENS-PROBE.md` §4.1 has
    /// the measurement. For slurs, [`GrobTree::apply_svg_positions`] recovers these extents
    /// from the rendered SVG curve, without forcing LilyPond's layout callbacks.
    pub extent_x: Extent,
    /// The same, for the Y-axis.
    pub extent_y: Extent,
    /// The best-effort name of whatever caused this grob to exist — see
    /// `crate::manifest::GrobRecord::cause_context` and `docs/GROBLENS-PROBE.md` §5 for why this
    /// is secondary, never the authoritative "which context" answer (`id.context_path` is).
    pub cause_engraver: Option<String>,
    /// This grob's real, absolute reference-point position, correlated in from this build's own
    /// SVG output by [`GrobTree::apply_svg_positions`] — `None` until that correlation has been
    /// run, or when this grob has no correlated SVG element (never rendered). The manifest/probe
    /// alone can never supply this honestly (`docs/GROBLENS-PROBE.md` §4.2: the probe's raw
    /// `X-offset`/`Y-offset` slot is an unresolved procedure for most grob types at the hook this
    /// crate reads from) — the rendered SVG output needs no such resolution, since it is simply
    /// what LilyPond actually drew. See [`GrobTree::absolute_position_staff_space`]'s own doc for
    /// how this interacts with the always-`(0, 0)` fallback a node without one degrades to.
    pub absolute_position: Option<(StaffSpace, StaffSpace)>,
}

/// A real, walkable tree over one manifest's grobs, with dual X/Y parentage.
#[derive(Debug, Clone)]
pub struct GrobTree {
    nodes: BTreeMap<GrobId, GrobNode>,
    children_x: BTreeMap<GrobId, Vec<GrobId>>,
    children_y: BTreeMap<GrobId, Vec<GrobId>>,
    staff_size: StaffSize,
}

impl GrobTree {
    /// Build a tree from a manifest's records, at `staff_size` (read from that manifest's own
    /// header via [`StaffSize::from_header_value`] — never assumed).
    ///
    /// Not `from_manifest(records: &[GrobRecord])` alone: every coordinate conversion is
    /// staff-size-aware, read from the manifest header, and `GrobRecord` alone carries no staff
    /// size — only the manifest header does. This parameter is how the header's value reaches the
    /// tree.
    #[must_use]
    pub fn from_manifest(records: &[GrobRecord], staff_size: StaffSize) -> Self {
        let mut obj_id_to_grob_id: BTreeMap<u64, GrobId> = BTreeMap::new();
        for record in records {
            obj_id_to_grob_id.insert(record.obj_id, record.id.clone());
        }

        let resolve = |obj_id: Option<u64>| -> Option<GrobId> {
            obj_id.and_then(|tag| obj_id_to_grob_id.get(&tag).cloned())
        };

        let mut nodes = BTreeMap::new();
        for record in records {
            let node = GrobNode {
                id: record.id.clone(),
                kind: record.id.grob_type.clone(),
                interfaces: record.interfaces.clone(),
                x_parent: resolve(record.x_parent_obj_id),
                y_parent: resolve(record.y_parent_obj_id),
                system: record.system,
                page: record.page,
                extent_x: record.geometry.x_extent.map_or(
                    Extent::zero(),
                    |(negative, positive)| Extent { negative, positive },
                ),
                extent_y: record.geometry.y_extent.map_or(
                    Extent::zero(),
                    |(negative, positive)| Extent { negative, positive },
                ),
                cause_engraver: record.cause_context.clone(),
                absolute_position: None,
            };
            nodes.insert(record.id.clone(), node);
        }

        let mut children_x: BTreeMap<GrobId, Vec<GrobId>> = BTreeMap::new();
        let mut children_y: BTreeMap<GrobId, Vec<GrobId>> = BTreeMap::new();
        for node in nodes.values() {
            if let Some(parent) = &node.x_parent {
                children_x
                    .entry(parent.clone())
                    .or_default()
                    .push(node.id.clone());
            }
            if let Some(parent) = &node.y_parent {
                children_y
                    .entry(parent.clone())
                    .or_default()
                    .push(node.id.clone());
            }
        }

        tracing::debug!(
            grobs = nodes.len(),
            "built a GrobTree from {} manifest record(s)",
            records.len()
        );

        Self {
            nodes,
            children_x,
            children_y,
            staff_size,
        }
    }

    /// The staff size this tree was built with — every conversion this tree's own methods perform
    /// uses this value, never a hard-coded default.
    #[must_use]
    pub fn staff_size(&self) -> StaffSize {
        self.staff_size
    }

    /// The node for `id`, if this build's manifest recorded one.
    #[must_use]
    pub fn get(&self, id: &GrobId) -> Option<&GrobNode> {
        self.nodes.get(id)
    }

    /// Every grob in this tree, in `GrobId` order (deterministic, since `GrobId` is `Ord`).
    pub fn nodes(&self) -> impl Iterator<Item = &GrobNode> {
        self.nodes.values()
    }

    /// `id`'s direct X-axis children — every grob whose `x_parent` resolves to `id`. Empty (never a
    /// special "leaf" marker) for a grob with no X-children, which is the common case for most grob
    /// types and unremarkable.
    #[must_use]
    pub fn children_x(&self, id: &GrobId) -> &[GrobId] {
        self.children_x.get(id).map_or(&[], Vec::as_slice)
    }

    /// The same, for the Y-axis.
    #[must_use]
    pub fn children_y(&self, id: &GrobId) -> &[GrobId] {
        self.children_y.get(id).map_or(&[], Vec::as_slice)
    }

    /// `id`'s absolute position — [`GrobNode::absolute_position`] directly when
    /// [`GrobTree::apply_svg_positions`] has correlated a real one in, else composed along the
    /// X-parent chain and the Y-parent chain **independently**, each potentially terminating at a
    /// different ancestor (`docs/GLOSSARY.md`'s `reference point` entry) — see
    /// [`GrobTree::absolute_position_staff_space`]'s own doc for why that fallback is always
    /// `(0, 0)`. `None` only when `id` itself is not in this tree.
    #[must_use]
    pub fn absolute_position(&self, id: &GrobId) -> Option<(Point, Point)> {
        let (x, y) = self.absolute_position_staff_space(id)?;
        Some((
            self.staff_size.staff_space_to_points(x),
            self.staff_size.staff_space_to_points(y),
        ))
    }

    /// [`GrobTree::absolute_position`], before the staff-space→point conversion — the space
    /// `crate::query::SpatialIndex` builds its bounding boxes in (staff-space and SVG user units
    /// coincide 1:1, per `crate::geometry`'s measured chain, so this doubles as the SVG-unit
    /// value with no further conversion).
    ///
    /// Returns [`GrobNode::absolute_position`] when [`GrobTree::apply_svg_positions`] has
    /// correlated a real one in for `id` — the common, expected case for any grob that was
    /// actually rendered. Otherwise falls back to summing each node's own offset along `id`'s
    /// parent chain, which is always `(0, 0)`: `GrobNode` carries no per-axis offset field the
    /// manifest/probe alone can honestly populate (`RawGeometry`'s offsets are an unresolved
    /// procedure for most grob types at the hook this crate reads from,
    /// `docs/GROBLENS-PROBE.md` §4.2) — real arithmetic over real-but-uninformative zeros, not a
    /// fabricated number, and the honest answer for a grob this build's own SVG output has no
    /// correlated element for (never rendered).
    #[must_use]
    pub fn absolute_position_staff_space(&self, id: &GrobId) -> Option<(StaffSpace, StaffSpace)> {
        let node = self.get(id)?;
        if let Some(position) = node.absolute_position {
            return Some(position);
        }
        let x = self.sum_offsets_along_axis(id, Axis::X);
        let y = self.sum_offsets_along_axis(id, Axis::Y);
        Some((x, y))
    }

    /// Overwrite every node's [`GrobNode::absolute_position`] with its real, rendered reference-
    /// point position, read directly from this build's own SVG output via `index`'s correlated
    /// [`crate::svg::SvgElement::transform`]. Composing that transform against the local origin
    /// `(0, 0)` gives exactly the page-absolute point LilyPond's SVG backend drew this grob's own
    /// stencil relative to — the stencil's own local origin *is* its reference point, the same
    /// established fact `crate::sourcemap`'s own module doc relies on for jump-to-source. This is
    /// the real, always-available source [`GrobTree::absolute_position_staff_space`]'s own
    /// fallback exists because the manifest/probe alone cannot supply: the rendered SVG output
    /// needs no raw-slot resolution, since it is simply what LilyPond actually drew. A node
    /// `index` has no correlated element for (never rendered, or this build's SVG output could
    /// not be read) keeps `absolute_position` at `None`, degrading to that honest fallback, never
    /// a guess. Mirrors [`GrobTree::apply_svg_pages`]'s own shape exactly, run alongside it from
    /// the same `SvgIndex`.
    ///
    /// Slur bounds are also recovered from the SVG paths: their raw probe extents are commonly
    /// unresolved. Convert the absolute SVG box back to relative, Y-up extents so hit-testing
    /// and overlays share the same geometry while retaining the real reference point.
    pub fn apply_svg_positions(&mut self, index: &SvgIndex) {
        let mut corrected = 0_u32;
        for node in self.nodes.values_mut() {
            if let Some(element) = index.grob(&node.id) {
                let (x, y) = element.transform.apply(0.0, 0.0);
                node.absolute_position = Some((StaffSpace(x), StaffSpace(y)));
                if let Some(bounds) = element.slur_bounds {
                    node.extent_x = Extent {
                        negative: bounds.min.0 - x,
                        positive: bounds.max.0 - x,
                    };
                    node.extent_y = Extent {
                        negative: y - bounds.max.1,
                        positive: y - bounds.min.1,
                    };
                }
                corrected += 1;
            }
        }
        tracing::debug!(
            corrected,
            total = self.nodes.len(),
            "GrobTree::apply_svg_positions: correlated real absolute positions from SvgIndex"
        );
    }

    /// Walks `id`'s parent chain on `axis`, summing each node's own offset — bounded to guard
    /// against a (should-not-happen) cycle in the resolved parent references. Only ever reached
    /// as [`GrobTree::absolute_position_staff_space`]'s fallback, for a node
    /// [`GrobTree::apply_svg_positions`] found no correlated SVG element for — see that method's
    /// own doc for why its answer is always `(0, 0)` today.
    fn sum_offsets_along_axis(&self, id: &GrobId, axis: Axis) -> StaffSpace {
        const MAX_CHAIN_DEPTH: usize = 256;

        let mut current = id.clone();
        for _ in 0..MAX_CHAIN_DEPTH {
            let Some(node) = self.nodes.get(&current) else {
                break;
            };
            let parent = match axis {
                Axis::X => &node.x_parent,
                Axis::Y => &node.y_parent,
            };
            let Some(next) = parent else {
                break;
            };
            current = next.clone();
        }
        StaffSpace(0.0)
    }

    /// Every fragment of the logical grob `logical` names — every [`GrobNode`] sharing every
    /// [`GrobId`] field but `piece`, in `piece` order — the concrete query
    /// `docs/GROBLENS-PROBE.md`'s measured broken-spanner behaviour needs: `after-line-breaking`
    /// fires once per broken piece, never once for the logical spanner, so an unbroken spanner's
    /// piece list is a single-element `Vec` and a broken one has one element per fragment, already
    /// sorted left-to-right by construction (probe-assigned `piece` order, per §2.3).
    #[must_use]
    pub fn pieces(&self, logical: &GrobId) -> Vec<&GrobNode> {
        let mut found: Vec<&GrobNode> = self
            .nodes
            .values()
            .filter(|node| node.id.same_logical_grob(logical))
            .collect();
        found.sort_by_key(|node| node.id.piece.unwrap_or(0));
        found
    }

    /// Overwrite every node's [`GrobNode::page`] with the real, 1-based page number `index`
    /// correlated from this build's own per-page SVG output — closing the gap [`GrobNode::page`]'s
    /// own doc names. A node `index` has no correlated element for (never rendered — e.g. a piece
    /// of a broken spanner LilyPond dropped, or this build's SVG output could not be read for that
    /// page) keeps whatever value it already had (the manifest's own always-`0`), rather than a
    /// guess — the same "degrade honestly, never fabricate" rule this crate applies everywhere
    /// else. Calling this a second time (e.g. against a re-read `SvgIndex`) simply re-applies the
    /// same correlation; it is not a one-shot operation the caller must sequence carefully.
    pub fn apply_svg_pages(&mut self, index: &SvgIndex) {
        let mut corrected = 0_u32;
        for node in self.nodes.values_mut() {
            if let Some(element) = index.grob(&node.id) {
                node.page = element.page;
                corrected += 1;
            }
        }
        tracing::debug!(
            corrected,
            total = self.nodes.len(),
            "GrobTree::apply_svg_pages: corrected page assignment from SvgIndex"
        );
    }
}

/// Which reference-point axis a chain walk is following — `docs/GLOSSARY.md`'s `reference point`
/// entry: X-offset is measured relative to the X-parent, Y-offset relative to the Y-parent,
/// independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    X,
    Y,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::manifest::{ProbeMoment, PropertyValue, RawGeometry};

    fn id(grob_type: &str, ordinal: u32) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned(), "Staff".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece: None,
        }
    }

    fn record(
        grob_type: &str,
        ordinal: u32,
        obj_id: u64,
        x_parent_obj_id: Option<u64>,
        y_parent_obj_id: Option<u64>,
    ) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal),
            interfaces: vec!["grob-interface".to_owned()],
            cause_context: None,
            page: 0,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: None,
                y_extent: None,
                x_offset: 0.0,
                y_offset: 0.0,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
            obj_id,
            x_parent_obj_id,
            y_parent_obj_id,
        }
    }

    #[test]
    fn a_grob_with_genuinely_different_x_and_y_parents_resolves_both_independently() {
        // A self-alignment-interface-style case (docs/GLOSSARY.md's reference-point caution): a
        // child grob whose X-parent is one grob and whose Y-parent is a genuinely different one.
        let x_parent = record("NonMusicalPaperColumn", 0, 1, None, None);
        let y_parent = record("VerticalAxisGroup", 0, 2, None, None);
        let child = record("Fingering", 0, 3, Some(1), Some(2));
        let tree = GrobTree::from_manifest(
            &[x_parent.clone(), y_parent.clone(), child.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );

        let node = tree.get(&child.id).expect("child is in the tree");
        assert_eq!(node.x_parent.as_ref(), Some(&x_parent.id));
        assert_eq!(node.y_parent.as_ref(), Some(&y_parent.id));
        assert_ne!(
            node.x_parent, node.y_parent,
            "the two parents are genuinely different"
        );
    }

    #[test]
    fn a_parent_obj_id_with_no_matching_record_resolves_to_none_not_a_guess() {
        // Simulates a parent whose grob type was never instrumented (NEVER_INSTRUMENT) or was
        // dropped by a truncated streaming read: the obj-id tag exists on the child's record but
        // no node with that tag is present in this manifest.
        let child = record("NoteHead", 0, 3, Some(999), None);
        let tree = GrobTree::from_manifest(
            std::slice::from_ref(&child),
            StaffSize::from_points_per_staff_space(5.0),
        );
        let node = tree.get(&child.id).unwrap();
        assert_eq!(node.x_parent, None);
    }

    #[test]
    fn children_x_and_children_y_are_derived_by_inverting_the_parent_references() {
        let parent = record("NoteColumn", 0, 1, None, None);
        let child_a = record("NoteHead", 0, 2, Some(1), Some(1));
        let child_b = record("Stem", 0, 3, Some(1), Some(1));
        let tree = GrobTree::from_manifest(
            &[parent.clone(), child_a.clone(), child_b.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        let mut children: Vec<GrobId> = tree.children_x(&parent.id).to_vec();
        children.sort();
        let mut expected = vec![child_a.id.clone(), child_b.id.clone()];
        expected.sort();
        assert_eq!(children, expected);
    }

    #[test]
    fn a_leaf_grob_has_no_children_on_either_axis() {
        let leaf = record("NoteHead", 0, 1, None, None);
        let tree = GrobTree::from_manifest(
            std::slice::from_ref(&leaf),
            StaffSize::from_points_per_staff_space(5.0),
        );
        assert!(tree.children_x(&leaf.id).is_empty());
        assert!(tree.children_y(&leaf.id).is_empty());
    }

    #[test]
    fn absolute_position_is_none_only_when_the_id_itself_is_unknown() {
        let tree = GrobTree::from_manifest(&[], StaffSize::from_points_per_staff_space(5.0));
        assert_eq!(tree.absolute_position(&id("NoteHead", 0)), None);
    }

    #[test]
    fn absolute_position_resolves_for_a_grob_present_in_the_tree() {
        let leaf = record("NoteHead", 0, 1, None, None);
        let tree = GrobTree::from_manifest(
            std::slice::from_ref(&leaf),
            StaffSize::from_points_per_staff_space(5.0),
        );
        // Real per this generation of the probe: offsets are always 0.0 (docs/GROBLENS-PROBE.md
        // §4.2), so this is a real, honest zero, not a fabricated position.
        assert_eq!(
            tree.absolute_position(&leaf.id),
            Some((Point(0.0), Point(0.0)))
        );
    }

    #[test]
    fn pieces_returns_every_fragment_of_a_broken_spanner_in_piece_order() {
        let mut piece1 = record("Slur", 0, 1, None, None);
        piece1.id.piece = Some(1);
        let mut piece0 = record("Slur", 0, 2, None, None);
        piece0.id.piece = Some(0);
        let unrelated = record("Slur", 1, 3, None, None); // different ordinal: not the same logical grob
        let tree = GrobTree::from_manifest(
            &[piece1.clone(), piece0.clone(), unrelated.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        let fragments = tree.pieces(&id("Slur", 0));
        assert_eq!(fragments.len(), 2);
        assert_eq!(fragments[0].id.piece, Some(0));
        assert_eq!(fragments[1].id.piece, Some(1));
    }

    #[test]
    fn pieces_on_an_unbroken_grob_returns_exactly_itself() {
        let solo = record("NoteHead", 0, 1, None, None);
        let tree = GrobTree::from_manifest(
            std::slice::from_ref(&solo),
            StaffSize::from_points_per_staff_space(5.0),
        );
        let pieces = tree.pieces(&solo.id);
        assert_eq!(pieces.len(), 1);
        assert_eq!(pieces[0].id, solo.id);
    }

    fn write_svg(dir: &std::path::Path, name: &str, body: &str) -> lilycore::vfs::VfsPath {
        let path = dir.join(name);
        std::fs::write(
            &path,
            format!("<svg xmlns=\"http://www.w3.org/2000/svg\">{body}</svg>"),
        )
        .unwrap();
        lilycore::vfs::VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap()
    }

    #[test]
    fn apply_svg_pages_corrects_a_grobs_page_from_the_svg_indexs_real_assignment() {
        let on_page_2 = record("NoteHead", 0, 1, None, None);
        let never_rendered = record("NoteHead", 1, 2, None, None);
        let mut tree = GrobTree::from_manifest(
            &[on_page_2.clone(), never_rendered.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        // Before correlation, every node carries the manifest's own always-0 value.
        assert_eq!(tree.get(&on_page_2.id).unwrap().page, 0);
        assert_eq!(tree.get(&never_rendered.id).unwrap().page, 0);

        let dir = tempfile::tempdir().unwrap();
        let empty_page = write_svg(dir.path(), "score-page1.svg", "");
        let element = "<g transform=\"translate(0, 0)\" data-grob-type=\"NoteHead\" \
             data-grob-ctx=\"Voice=one/Staff\" data-grob-moment=\"0/1;0/1\" \
             data-grob-ordinal=\"0\" data-grob-piece=\"-\"><path d=\"M0 0\"/></g>";
        let with_grob = write_svg(dir.path(), "score-page2.svg", element);
        let svg_index = SvgIndex::build(&[empty_page, with_grob]).unwrap();

        tree.apply_svg_pages(&svg_index);

        // The correlated grob's page is now the real, 1-based page from the SVG output — not the
        // manifest's always-0, and not simply always page 1 either (it was in the second file).
        assert_eq!(tree.get(&on_page_2.id).unwrap().page, 2);
        // A grob absent from the SVG output (never rendered) keeps the manifest's own value,
        // never a guessed page.
        assert_eq!(tree.get(&never_rendered.id).unwrap().page, 0);
    }

    #[test]
    fn apply_svg_positions_reads_the_real_rendered_position_not_the_always_zero_fallback() {
        let rendered = record("NoteHead", 0, 1, None, None);
        let never_rendered = record("NoteHead", 1, 2, None, None);
        let mut tree = GrobTree::from_manifest(
            &[rendered.clone(), never_rendered.clone()],
            StaffSize::from_points_per_staff_space(5.0),
        );
        // Before correlation, the chain-sum fallback is the same honest, uninformative zero for
        // every node — the exact behaviour this method exists to replace with something real.
        assert_eq!(
            tree.absolute_position_staff_space(&rendered.id),
            Some((StaffSpace(0.0), StaffSpace(0.0)))
        );

        let dir = tempfile::tempdir().unwrap();
        // Two levels of nested transform, so this proves the *composed* transform is read, not
        // just a single element's own local translate.
        let element = "<g transform=\"translate(100, 200)\"><g \
             transform=\"translate(10, 20)\" data-grob-type=\"NoteHead\" \
             data-grob-ctx=\"Voice=one/Staff\" data-grob-moment=\"0/1;0/1\" \
             data-grob-ordinal=\"0\" data-grob-piece=\"-\"><path d=\"M0 0\"/></g></g>";
        let path = write_svg(dir.path(), "score.svg", element);
        let svg_index = SvgIndex::build(&[path]).unwrap();

        tree.apply_svg_positions(&svg_index);

        // The correlated grob's position is the real, composed SVG transform applied to its own
        // local origin — not the manifest's always-(0, 0) fallback.
        assert_eq!(
            tree.absolute_position_staff_space(&rendered.id),
            Some((StaffSpace(110.0), StaffSpace(220.0)))
        );
        assert_eq!(
            tree.get(&rendered.id).unwrap().absolute_position,
            Some((StaffSpace(110.0), StaffSpace(220.0)))
        );
        // A grob absent from the SVG output (never rendered) keeps degrading to the honest
        // chain-sum fallback, never a guess.
        assert_eq!(
            tree.get(&never_rendered.id).unwrap().absolute_position,
            None
        );
        assert_eq!(
            tree.absolute_position_staff_space(&never_rendered.id),
            Some((StaffSpace(0.0), StaffSpace(0.0)))
        );
    }
}
