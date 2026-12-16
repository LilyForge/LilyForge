// SPDX-License-Identifier: MIT OR Apache-2.0

//! Exact skyline geometry — [`SweepAxis`], [`ObjectProfile`] and [`penetration`]. Reuses
//! `groblens::geometry::{Extent, Skyline, SkylinePair}`; this module never implements coordinate
//! conversion or a second geometry engine, per the crate's own architecture boundary.
//!
//! # An object's profile is the union of its own pieces, never one bounding box across them
//!
//! A broken spanner's [`GrobTree::pieces`] are separate fragments with a real gap between them (a
//! different system, even a different page). [`ObjectProfile::build`] unions each piece's own
//! single-box skyline rather than taking one box spanning the first piece's start to the last
//! piece's end: broken spanners are handled per piece, and distant fragments are never merged into
//! one bounding region. Two skylines with a `NEG_INFINITY` gap between them correctly report no
//! obstruction in that gap; one bounding box across both pieces would not.
//!
//! # Above/below, and why this is not a claim about LilyPond's own sign convention
//!
//! `groblens::geometry::SkylinePair` mirrors `ly:skyline-pair?`'s two named fields without
//! claiming to reproduce LilyPond's own internal representation (`docs/GLOSSARY.md`'s `skyline`
//! entry already documents this crate's deliberate piecewise-constant simplification). This module
//! adopts one plain, self-consistent convention, proven correct by this module's own tests rather
//! than by appeal to LilyPond's C++: `above` is the skyline of an object's own **greater**-value
//! edge along the height axis (`Extent::positive`, composed with the object's absolute position);
//! `below` is the skyline of its **lesser**-value edge (`Extent::negative`). [`penetration`] then
//! asks, at each swept position, whether the interval `[below(x), above(x)]` of one object and the
//! other's overlap — the general shape-aware test this module exists to provide instead of a
//! bounding-box intersection.
//!
//! # Honest limits, given today's probe
//!
//! `GrobNode::extent_x`/`extent_y` are real for many grob types (`NoteHead`, `LyricText`, `Stem`'s
//! own `X-extent`) — a non-forcing `ly:grob-property-data` read, measured byte-identical across the
//! full fixture corpus (`docs/GROBLENS-PROBE.md` §4.1) — and an honest
//! [`groblens::geometry::Extent::zero`] for grob types whose raw slot was still unresolved at
//! `after-line-breaking` (`Stem`'s `Y-extent`, `LyricHyphen`). Every grob's absolute position
//! remains a placeholder (always the origin, §4.2) — the forcing read that would produce a real
//! value was measured to perturb layout, and offset's own non-forcing read, while measured safe
//! too, has not been wired in (a manifest field-type change not yet made; §4.2 records it as the
//! concrete next step). The algorithm below is real and exact over whatever
//! `Extent`/absolute-position data it is given; run against today's manifest, a real extent shape
//! is composed against a shared, uninformative offset — real size, not yet fully accurate placement
//! — which [`super::collisions`] reports through [`crate::analysis::AnalysisCompleteness`] rather
//! than silently.

use groblens::geometry::{Skyline, SkylinePair, StaffSpace};
use groblens::manifest::GrobId;
use groblens::model::GrobTree;

/// Which absolute axis a skyline sweeps along, and which axis it measures height on. LilyPond's own
/// `vertical-skylines` sweeps X and measures Y (the common case: note/stem, text/staff,
/// dynamic/staff); `horizontal-skylines` sweeps Y and measures X (adjacent non-musical columns,
/// inter-staff spacing measured horizontally). Most `CollisionKind` variants need the former; both
/// are implemented identically, parameterised by which absolute coordinate plays which role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepAxis {
    /// Sweep X, measure height on Y — the common vertical-stacking collision.
    Vertical,
    /// Sweep Y, measure height on X — a horizontal-adjacency collision.
    Horizontal,
}

/// One (logical, possibly broken) object's real geometric profile: the union, across every piece
/// [`GrobTree::pieces`] returns, of that piece's own box — never a single box spanning every
/// piece. See the module documentation.
#[derive(Debug, Clone)]
pub struct ObjectProfile {
    /// The union skyline pair.
    pub skylines: SkylinePair,
    /// Every piece that actually contributed a box (had a resolvable absolute position) — the
    /// evidence trail for [`super::classify`].
    pub contributing_pieces: Vec<GrobId>,
    /// The swept axis's own extent this profile occupies — the union of every contributing
    /// piece's sweep-axis interval, used to bound candidate/interval reporting.
    pub sweep_extent: (f64, f64),
}

impl ObjectProfile {
    /// Build the profile for `logical`'s every piece in `tree`, along `axis`. `None` when not one
    /// piece resolved an absolute position — an unanalysable object: an unknown absolute position
    /// yields an unanalysable pair, never zero coordinates (this function returns `None` rather
    /// than a fabricated origin-centered box in that case; a caller must not construct a profile
    /// from a grob it could not place).
    #[must_use]
    pub fn build(tree: &GrobTree, logical: &GrobId, axis: SweepAxis) -> Option<Self> {
        let pieces = tree.pieces(logical);
        let mut above_buildings = Vec::new();
        let mut below_buildings = Vec::new();
        let mut contributing_pieces = Vec::new();
        let mut sweep_min = f64::INFINITY;
        let mut sweep_max = f64::NEG_INFINITY;

        for piece in pieces {
            let Some((abs_x, abs_y)) = tree.absolute_position_staff_space(&piece.id) else {
                continue;
            };
            let (sweep_extent, height_extent) = match axis {
                SweepAxis::Vertical => (piece.extent_x, piece.extent_y),
                SweepAxis::Horizontal => (piece.extent_y, piece.extent_x),
            };
            if sweep_extent.is_empty() && height_extent.is_empty() {
                // A degenerate point contributes nothing to either skyline but is not an error —
                // `Extent::zero` is exactly today's honest placeholder value (module docs).
                continue;
            }
            // Which physical axis (X or Y) plays the sweep/height role swaps with `axis`, but
            // X and Y themselves are composed with an absolute coordinate differently — `Extent`'s
            // own "positive means up" convention is the *opposite* sign of Y's own always-SVG-
            // Y-down absolute coordinates, never so for X (`Extent::absolute_range_y`'s own doc
            // has the full derivation, confirmed against a real build). Picking the matching
            // method per physical axis, not per sweep/height role, is what keeps this correct
            // for both `SweepAxis` variants rather than only the one whichever bug was tuned
            // against.
            let (sweep_range, height_range) = match axis {
                SweepAxis::Vertical => (
                    sweep_extent.absolute_range_x(abs_x.0),
                    height_extent.absolute_range_y(abs_y.0),
                ),
                SweepAxis::Horizontal => (
                    sweep_extent.absolute_range_y(abs_y.0),
                    height_extent.absolute_range_x(abs_x.0),
                ),
            };
            let (start, end) = sweep_range;
            if end <= start {
                continue;
            }
            let (bottom, top) = height_range;
            above_buildings.push((start, end, top));
            below_buildings.push((start, end, bottom));
            sweep_min = sweep_min.min(start);
            sweep_max = sweep_max.max(end);
            contributing_pieces.push(piece.id.clone());
        }

        if contributing_pieces.is_empty() {
            return None;
        }

        Some(Self {
            skylines: SkylinePair {
                above: Skyline::from_buildings(&above_buildings),
                below: Skyline::from_buildings(&below_buildings),
            },
            contributing_pieces,
            sweep_extent: (sweep_min, sweep_max),
        })
    }
}

/// The result of comparing two [`ObjectProfile`]s along their shared sweep axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Penetration {
    /// The two objects' sweep-axis extents do not overlap at all — there is no position at which
    /// either occupies the same coordinate, so no geometric pair exists to report.
    NoSweepOverlap,
    /// A real geometric relationship: the signed minimum clearance (negative means the deepest
    /// overlap; positive means the closest approach without touching) and the sweep-axis interval
    /// over which that extremum was measured.
    Measured {
        /// Negative: overlap depth. Zero: exact contact. Positive: clearance.
        signed_clearance: StaffSpace,
        /// The sweep-axis sub-interval where `signed_clearance` occurs.
        interval: (f64, f64),
    },
}

/// Exact skyline-vs-skyline penetration between `a` and `b`, restricted to the sweep-axis range
/// where both profiles are actually present (`ObjectProfile::sweep_extent` intersected). Exact, not
/// sampled: both profiles are piecewise-constant, so the interval-overlap function
/// `min(above_a, above_b) - max(below_a, below_b)` is itself piecewise-constant, and its extremum
/// over any sub-interval occurs at one of that sub-interval's own breakpoints — the union of every
/// building boundary from all four skylines involved. The test is exact, and never sampled.
#[must_use]
pub fn penetration(a: &ObjectProfile, b: &ObjectProfile) -> Penetration {
    let lo = a.sweep_extent.0.max(b.sweep_extent.0);
    let hi = a.sweep_extent.1.min(b.sweep_extent.1);
    if lo >= hi {
        return Penetration::NoSweepOverlap;
    }

    let mut breakpoints: Vec<f64> = std::iter::once(lo)
        .chain(
            [
                &a.skylines.above,
                &a.skylines.below,
                &b.skylines.above,
                &b.skylines.below,
            ]
            .iter()
            .flat_map(|sky| sky.to_buildings())
            .flat_map(|(start, end, _)| [start, end])
            .filter(|&x| x > lo && x < hi),
        )
        .collect();
    breakpoints.push(hi);
    breakpoints.sort_by(f64::total_cmp);
    breakpoints.dedup_by(|x, y| (*x - *y).abs() < f64::EPSILON);

    // `deepest_overlap` tracks max(top - bottom) over the range: the point of greatest positive
    // overlap, or (when nowhere overlapping) the least-negative gap — i.e. the point of closest
    // approach. The design asks for "signed minimum clearance/penetration": negative means collision
    // (this module's sign, matching the "negative clearance is collision" — the
    // opposite sign from `top - bottom`), so the reported value is `-deepest_overlap`.
    let mut deepest_overlap = f64::NEG_INFINITY;
    let mut at = (lo, hi);
    for window in breakpoints.windows(2) {
        let (start, end) = (window[0], window[1]);
        let mid = f64::midpoint(start, end);
        let top = a
            .skylines
            .above
            .height_at(mid)
            .min(b.skylines.above.height_at(mid));
        let bottom = a
            .skylines
            .below
            .height_at(mid)
            .max(b.skylines.below.height_at(mid));
        if !top.is_finite() || !bottom.is_finite() {
            // One side does not occupy this sub-interval at all (a gap between broken-spanner
            // pieces, or a sweep-range edge) — no obstruction here, never a fabricated overlap.
            continue;
        }
        let overlap = top - bottom;
        if overlap > deepest_overlap {
            deepest_overlap = overlap;
            at = (start, end);
        }
    }

    if !deepest_overlap.is_finite() {
        return Penetration::NoSweepOverlap;
    }

    Penetration::Measured {
        signed_clearance: StaffSpace(-deepest_overlap),
        interval: at,
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::needless_pass_by_value
    )]

    use super::*;
    use groblens::geometry::StaffSize;
    use groblens::manifest::{GrobRecord, ProbeMoment, PropertyValue, RawGeometry};

    fn id(grob_type: &str, ordinal: u32, piece: Option<u32>) -> GrobId {
        GrobId {
            grob_type: grob_type.to_owned(),
            context_path: vec!["Voice=one".to_owned()],
            moment: ProbeMoment::zero(),
            ordinal,
            piece,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record(
        grob_type: &str,
        ordinal: u32,
        piece: Option<u32>,
        obj_id: u64,
        x_extent: (f64, f64),
        y_extent: (f64, f64),
        x_offset: f64,
        y_offset: f64,
    ) -> GrobRecord {
        GrobRecord {
            id: id(grob_type, ordinal, piece),
            interfaces: Vec::new(),
            cause_context: None,
            page: 0,
            system: Some(0),
            geometry: RawGeometry {
                x_extent: Some(x_extent),
                y_extent: Some(y_extent),
                x_offset,
                y_offset,
            },
            properties: Vec::<(String, PropertyValue)>::new(),
            obj_id,
            x_parent_obj_id: None,
            y_parent_obj_id: None,
        }
    }

    /// `absolute_position_staff_space` sums a parent chain that, per `groblens::model::tree`'s own
    /// documented placeholder, always contributes zero — so to build genuinely non-degenerate test
    /// geometry we bake the "absolute" position directly into each record's own extent, exactly as
    /// `groblens::query::spatial`'s own tests already do for the same reason.
    fn tree_of(records: Vec<GrobRecord>) -> GrobTree {
        GrobTree::from_manifest(&records, StaffSize::from_points_per_staff_space(5.0))
    }

    #[test]
    fn two_flat_boxes_that_truly_overlap_report_negative_clearance() {
        let a = record("NoteHead", 0, None, 1, (0.0, 2.0), (0.0, 2.0), 0.0, 0.0);
        let b = record("Fingering", 0, None, 2, (1.0, 3.0), (1.0, 3.0), 0.0, 0.0);
        let tree = tree_of(vec![a.clone(), b.clone()]);
        let pa = ObjectProfile::build(&tree, &a.id, SweepAxis::Vertical).unwrap();
        let pb = ObjectProfile::build(&tree, &b.id, SweepAxis::Vertical).unwrap();
        let Penetration::Measured {
            signed_clearance, ..
        } = penetration(&pa, &pb)
        else {
            panic!("expected a measured overlap");
        };
        // a occupies y in [0,2], b occupies y in [1,3]; over the shared x range [1,2], the two
        // y-intervals overlap by 1 staff space, which this module's convention (negative =
        // collision, per the "negative clearance is collision") reports as -1.
        assert!(
            (signed_clearance.0 - -1.0).abs() < 1e-9,
            "{signed_clearance:?}"
        );
    }

    #[test]
    fn disjoint_boxes_report_positive_clearance_not_a_fabricated_overlap() {
        let a = record("NoteHead", 0, None, 1, (0.0, 1.0), (0.0, 1.0), 0.0, 0.0);
        let b = record("Fingering", 0, None, 2, (0.0, 1.0), (5.0, 6.0), 0.0, 0.0);
        let tree = tree_of(vec![a.clone(), b.clone()]);
        let pa = ObjectProfile::build(&tree, &a.id, SweepAxis::Vertical).unwrap();
        let pb = ObjectProfile::build(&tree, &b.id, SweepAxis::Vertical).unwrap();
        let Penetration::Measured {
            signed_clearance, ..
        } = penetration(&pa, &pb)
        else {
            panic!("expected a measured, non-overlapping result");
        };
        // a's top edge is at y=1, b's bottom edge is at y=5: a real gap of 4 staff spaces.
        assert!(
            (signed_clearance.0 - 4.0).abs() < 1e-9,
            "{signed_clearance:?}"
        );
    }

    #[test]
    fn a_bounding_box_over_two_broken_pieces_would_overlap_but_the_real_skyline_does_not() {
        // A slur broken across a line break: piece 0 sits at x [0,2] y [5,6]; piece 1 resumes far
        // away at x [50,52] y [5,6]. Naively bounding [0,52] would collide with anything at x=25;
        // the real skyline has a hole there — the leaf case of the broken-spanner requirement.
        let piece0 = record("Slur", 0, Some(0), 1, (0.0, 2.0), (5.0, 6.0), 0.0, 0.0);
        let piece1 = record("Slur", 0, Some(1), 2, (50.0, 52.0), (5.0, 6.0), 0.0, 0.0);
        let intruder = record("NoteHead", 1, None, 3, (24.0, 26.0), (5.5, 5.5), 0.0, 0.0);
        let tree = tree_of(vec![piece0.clone(), piece1.clone(), intruder.clone()]);

        let slur = ObjectProfile::build(&tree, &id("Slur", 0, None), SweepAxis::Vertical).unwrap();
        assert_eq!(slur.contributing_pieces.len(), 2, "both pieces contributed");

        let note = ObjectProfile::build(&tree, &intruder.id, SweepAxis::Vertical).unwrap();
        assert_eq!(
            penetration(&slur, &note),
            Penetration::NoSweepOverlap,
            "the real skyline has a gap at x=25; a bounding box across both pieces would not"
        );
    }

    #[test]
    fn no_sweep_overlap_when_the_ranges_never_meet() {
        let a = record("NoteHead", 0, None, 1, (0.0, 1.0), (0.0, 1.0), 0.0, 0.0);
        let b = record("Fingering", 0, None, 2, (10.0, 11.0), (0.0, 1.0), 0.0, 0.0);
        let tree = tree_of(vec![a.clone(), b.clone()]);
        let pa = ObjectProfile::build(&tree, &a.id, SweepAxis::Vertical).unwrap();
        let pb = ObjectProfile::build(&tree, &b.id, SweepAxis::Vertical).unwrap();
        assert_eq!(penetration(&pa, &pb), Penetration::NoSweepOverlap);
    }

    #[test]
    fn build_returns_none_when_no_piece_has_a_resolvable_position() {
        let tree = tree_of(Vec::new());
        assert!(
            ObjectProfile::build(&tree, &id("NoteHead", 0, None), SweepAxis::Vertical).is_none()
        );
    }
}
