// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Skyline`] and [`SkylinePair`] — the piecewise-constant outline LilyPond itself uses for
//! collision avoidance, never a bounding box.
//!
//! # Skylines, not bounding boxes
//!
//! `docs/GLOSSARY.md`'s `skyline` entry is explicit: "a collision analysis based on bounding boxes
//! would report overlaps that LilyPond deliberately allows." This crate does not build the
//! collision *analysis* itself — that is `grobtrace` — but it exposes the skyline operations
//! precise enough that `grobtrace` never needs to reach past this module for them: union (merging
//! two skylines into their combined outline) and the vertical gap between two skylines at a given
//! horizontal position.
//!
//! # A deliberate simplification relative to LilyPond's own internal representation
//!
//! LilyPond's internal skyline (`skyline.cc`) is piecewise **linear** — each "building" is a
//! trapezoid, not a rectangle. `docs/GLOSSARY.md`'s own `skyline` entry describes the concept as "a
//! piecewise-constant outline," which is the shape this module implements: each segment has a
//! single height across its whole horizontal span. This is sufficient for every operation the
//! collision analysis needs (union, gap-at-position) and keeps the type trivially testable against
//! hand-computed values; a future need for slanted segments can extend this type without changing
//! its public shape (segments would simply carry two heights instead of one).
//!
//! # Wire format
//!
//! `docs/GROBLENS-PROBE.md` §4.3 records that `GrobRecord::properties` — where a captured
//! `vertical-skylines`/`horizontal-skylines` value would live — is always empty in this generation
//! of the probe (a collection point dropped because reading it perturbed layout, not an oversight).
//! [`Skyline::from_buildings`] and [`Skyline::to_buildings`] are this module's side of the
//! conversion from LilyPond's own building list, ready for whichever future probe generation or
//! manifest extension actually carries skyline data; nothing in `crate::manifest` produces the
//! input they would consume yet.

/// A piecewise-constant outline: the height (in staff spaces, on whichever axis this skyline
/// measures) as a function of horizontal position. Height `f64::NEG_INFINITY` — this type's
/// default, and the height everywhere outside every stored segment — means "no obstruction here."
#[derive(Debug, Clone, PartialEq)]
pub struct Skyline {
    /// Sorted, non-overlapping `(start, end, height)` triples — `docs/GLOSSARY.md`'s "building"
    /// terminology, matching LilyPond's own internal name for one skyline segment. Gaps between
    /// segments (and before the first / after the last) are implicitly height `NEG_INFINITY`.
    buildings: Vec<(f64, f64, f64)>,
}

impl Default for Skyline {
    fn default() -> Self {
        Self::empty()
    }
}

impl Skyline {
    /// A skyline with no obstruction anywhere — height `NEG_INFINITY` everywhere.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            buildings: Vec::new(),
        }
    }

    /// Build a skyline from raw `(start, end, height)` buildings, in any order and possibly
    /// overlapping — the outer envelope (maximum height) is taken at every point, which is what
    /// combining several buildings into *one* skyline's own profile means. A building with
    /// `end <= start` is dropped as degenerate rather than corrupting the result.
    #[must_use]
    pub fn from_buildings(buildings: &[(f64, f64, f64)]) -> Self {
        let mut boundaries: Vec<f64> = buildings
            .iter()
            .filter(|(start, end, _)| end > start)
            .flat_map(|&(start, end, _)| [start, end])
            .collect();
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup_by(|a, b| (*a - *b).abs() < f64::EPSILON);

        let mut result = Vec::new();
        for window in boundaries.windows(2) {
            let (start, end) = (window[0], window[1]);
            let mid = f64::midpoint(start, end);
            let height = buildings
                .iter()
                .filter(|(bstart, bend, _)| *bstart <= mid && mid < *bend)
                .map(|&(_, _, h)| h)
                .fold(f64::NEG_INFINITY, f64::max);
            if height > f64::NEG_INFINITY {
                result.push((start, end, height));
            }
        }
        merge_adjacent_equal_height(&mut result);
        Self { buildings: result }
    }

    /// This skyline's own buildings, sorted and non-overlapping — the inverse of
    /// [`Skyline::from_buildings`] for a skyline this module itself produced.
    #[must_use]
    pub fn to_buildings(&self) -> Vec<(f64, f64, f64)> {
        self.buildings.clone()
    }

    /// The height at horizontal position `x` — `NEG_INFINITY` where no building covers it.
    #[must_use]
    pub fn height_at(&self, x: f64) -> f64 {
        self.buildings
            .iter()
            .find(|(start, end, _)| *start <= x && x < *end)
            .map_or(f64::NEG_INFINITY, |&(_, _, h)| h)
    }

    /// The union of `self` and `other`: the outline of both combined, height `max` at every point —
    /// `docs/GLOSSARY.md`'s "merging two skylines," the operation `grobtrace`'s collision detection
    /// needs to combine several grobs' skylines into one group profile.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        let mut buildings = self.buildings.clone();
        buildings.extend(other.buildings.iter().copied());
        Self::from_buildings(&buildings)
    }

    /// The lower-envelope counterpart to [`Skyline::union`]: height `min` at every point *that at
    /// least one of `self`/`other` actually covers*, rather than `f64::min` naively applied against
    /// an uncovered point's own `NEG_INFINITY` sentinel (which would report height `NEG_INFINITY` —
    /// "no obstruction" — wherever only one side has real data, silently erasing it).
    ///
    /// [`Skyline::union`]'s `max`-over-covered-points is the right merge for this crate's `above`
    /// convention (module doc: `above` is an object's own **greater**-value edge) — the combined
    /// `above` envelope of several objects is the greatest edge any of them reaches. `below` is the
    /// **lesser**-value edge, so its own combined envelope is symmetric but opposite: the *least*
    /// edge any contributing object reaches, i.e. `min`, not `max` — using `union` for a `below`
    /// merge would silently shrink the envelope toward zero instead of extending it outward.
    #[must_use]
    pub fn union_lower(&self, other: &Self) -> Self {
        let all: Vec<&(f64, f64, f64)> = self
            .buildings
            .iter()
            .chain(other.buildings.iter())
            .collect();
        let mut boundaries: Vec<f64> = all
            .iter()
            .filter(|(start, end, _)| end > start)
            .flat_map(|&&(start, end, _)| [start, end])
            .collect();
        boundaries.sort_by(f64::total_cmp);
        boundaries.dedup_by(|a, b| (*a - *b).abs() < f64::EPSILON);

        let mut result = Vec::new();
        for window in boundaries.windows(2) {
            let (start, end) = (window[0], window[1]);
            let mid = f64::midpoint(start, end);
            let height = all
                .iter()
                .filter(|(bstart, bend, _)| *bstart <= mid && mid < *bend)
                .map(|&&(_, _, h)| h)
                .fold(f64::INFINITY, f64::min);
            if height < f64::INFINITY {
                result.push((start, end, height));
            }
        }
        merge_adjacent_equal_height(&mut result);
        Self { buildings: result }
    }

    /// The vertical gap between `self` and `other` at horizontal position `position`:
    /// `self.height_at(position) - other.height_at(position)`. Meaningful when `self` is the
    /// *below* skyline of an object placed above `other`'s *above* skyline (or the equivalent
    /// on the horizontal axis) — a positive result is clearance, zero is touching, negative is
    /// overlap. Either skyline being `NEG_INFINITY` at `position` (no obstruction there) yields
    /// `f64::INFINITY` — unbounded clearance, not a nonsensical subtraction of two infinities.
    #[must_use]
    pub fn distance_at(&self, other: &Self, position: f64) -> f64 {
        let a = self.height_at(position);
        let b = other.height_at(position);
        match (a.is_finite(), b.is_finite()) {
            (true, true) => a - b,
            _ => f64::INFINITY,
        }
    }
}

/// Coalesce consecutive buildings of equal height into one, so `from_buildings` produces a
/// canonical, minimal segment list a caller can compare with `==` in a test.
fn merge_adjacent_equal_height(buildings: &mut Vec<(f64, f64, f64)>) {
    let mut merged: Vec<(f64, f64, f64)> = Vec::with_capacity(buildings.len());
    for &(start, end, height) in buildings.iter() {
        if let Some(last) = merged.last_mut() {
            if (last.1 - start).abs() < f64::EPSILON && (last.2 - height).abs() < f64::EPSILON {
                last.1 = end;
                continue;
            }
        }
        merged.push((start, end, height));
    }
    *buildings = merged;
}

/// The two skylines LilyPond's own `ly:skyline-pair?` bundles together, matching its documented
/// shape exactly (`docs/GLOSSARY.md`'s `skyline` entry cites the precise property names): one
/// pair for `vertical-skylines` (`above`/`below`), a structurally identical pair for
/// `horizontal-skylines` (`left`/`right`, via the same two named fields — the caller's own
/// context establishes which axis a given [`SkylinePair`] belongs to, matching `ly:skyline-pair?`
/// itself, which is likewise axis-agnostic in its own shape).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SkylinePair {
    /// `vertical-skylines`' above skyline, or `horizontal-skylines`' left skyline.
    pub above: Skyline,
    /// `vertical-skylines`' below skyline, or `horizontal-skylines`' right skyline.
    pub below: Skyline,
}

#[cfg(test)]
mod tests {
    // Comparing against the `NEG_INFINITY`/`INFINITY` sentinels is exact by construction here,
    // not the usual float-equality hazard `float_cmp` guards against.
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::float_cmp
    )]

    use super::*;

    #[test]
    fn an_empty_skyline_has_no_obstruction_anywhere() {
        let sky = Skyline::empty();
        assert_eq!(sky.height_at(0.0), f64::NEG_INFINITY);
        assert_eq!(sky.height_at(1000.0), f64::NEG_INFINITY);
    }

    #[test]
    fn a_single_building_is_read_back_at_its_own_height() {
        let sky = Skyline::from_buildings(&[(0.0, 4.0, 2.5)]);
        assert!((sky.height_at(0.0) - 2.5).abs() < 1e-12);
        assert!((sky.height_at(3.9) - 2.5).abs() < 1e-12);
        assert_eq!(sky.height_at(4.0), f64::NEG_INFINITY, "end is exclusive");
        assert_eq!(sky.height_at(-0.1), f64::NEG_INFINITY);
    }

    #[test]
    fn overlapping_buildings_take_the_maximum_height() {
        let sky = Skyline::from_buildings(&[(0.0, 4.0, 1.0), (2.0, 6.0, 3.0)]);
        // [0,2) height 1, [2,4) height 3 (max of 1 and 3), [4,6) height 3.
        assert!((sky.height_at(1.0) - 1.0).abs() < 1e-12);
        assert!((sky.height_at(3.0) - 3.0).abs() < 1e-12);
        assert!((sky.height_at(5.0) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn union_combines_two_disjoint_skylines() {
        let a = Skyline::from_buildings(&[(0.0, 2.0, 1.0)]);
        let b = Skyline::from_buildings(&[(2.0, 4.0, 5.0)]);
        let union = a.union(&b);
        assert!((union.height_at(1.0) - 1.0).abs() < 1e-12);
        assert!((union.height_at(3.0) - 5.0).abs() < 1e-12);
    }

    #[test]
    fn union_of_overlapping_skylines_takes_the_higher_one() {
        let a = Skyline::from_buildings(&[(0.0, 4.0, 1.0)]);
        let b = Skyline::from_buildings(&[(0.0, 4.0, 3.0)]);
        let union = a.union(&b);
        assert!((union.height_at(2.0) - 3.0).abs() < 1e-12);
    }

    #[test]
    fn union_lower_takes_the_minimum_where_both_sides_cover_a_point() {
        let a = Skyline::from_buildings(&[(0.0, 4.0, 3.0)]);
        let b = Skyline::from_buildings(&[(0.0, 4.0, 1.0)]);
        let merged = a.union_lower(&b);
        assert!((merged.height_at(2.0) - 1.0).abs() < 1e-12, "{merged:?}");
    }

    #[test]
    fn union_lower_keeps_the_one_side_that_covers_a_point_rather_than_erasing_it() {
        // Regression guard: naively `f64::min`-ing against an uncovered point's own
        // `NEG_INFINITY` sentinel would report "no obstruction" wherever only one side has data —
        // exactly the bug this method exists to avoid (see its own doc).
        let a = Skyline::from_buildings(&[(0.0, 2.0, 5.0)]);
        let b = Skyline::from_buildings(&[(2.0, 4.0, 9.0)]);
        let merged = a.union_lower(&b);
        assert!((merged.height_at(1.0) - 5.0).abs() < 1e-12, "{merged:?}");
        assert!((merged.height_at(3.0) - 9.0).abs() < 1e-12, "{merged:?}");
    }

    #[test]
    fn distance_at_is_the_hand_computed_gap_between_two_skylines() {
        // A grob's `below` skyline at height 2.0, the next system's `above` skyline at height 0.5:
        // the gap between them is 2.0 - 0.5 = 1.5 staff spaces.
        let below = Skyline::from_buildings(&[(0.0, 10.0, 2.0)]);
        let above = Skyline::from_buildings(&[(0.0, 10.0, 0.5)]);
        let gap = below.distance_at(&above, 5.0);
        assert!((gap - 1.5).abs() < 1e-12, "{gap}");
    }

    #[test]
    fn distance_at_is_negative_when_skylines_overlap() {
        let a = Skyline::from_buildings(&[(0.0, 10.0, 1.0)]);
        let b = Skyline::from_buildings(&[(0.0, 10.0, 2.0)]);
        let gap = a.distance_at(&b, 5.0);
        assert!((gap - -1.0).abs() < 1e-12, "{gap}");
    }

    #[test]
    fn distance_at_is_infinite_where_either_skyline_has_no_obstruction() {
        let a = Skyline::from_buildings(&[(0.0, 1.0, 1.0)]);
        let b = Skyline::empty();
        assert_eq!(a.distance_at(&b, 5.0), f64::INFINITY);
    }

    #[test]
    fn from_buildings_to_buildings_round_trips_non_overlapping_input() {
        let original = vec![(0.0, 2.0, 1.0), (2.0, 4.0, 3.0)];
        let sky = Skyline::from_buildings(&original);
        assert_eq!(sky.to_buildings(), original);
    }

    #[test]
    fn a_degenerate_building_with_end_before_start_is_dropped() {
        let sky = Skyline::from_buildings(&[(4.0, 1.0, 9.0)]);
        assert!(sky.to_buildings().is_empty());
    }

    #[test]
    fn skyline_pair_defaults_to_two_empty_skylines() {
        let pair = SkylinePair::default();
        assert_eq!(pair.above, Skyline::empty());
        assert_eq!(pair.below, Skyline::empty());
    }
}
