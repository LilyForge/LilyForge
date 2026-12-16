// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Extent`] — always relative, never an absolute page position.
//!
//! `docs/GLOSSARY.md`'s `extent` entry states the misunderstanding this type exists to make
//! impossible to fall into by accident: `(-0.6 . 0.6)` means "0.6 staff spaces either side of my
//! reference point", not a position on a page. No function in this crate returns an [`Extent`]
//! that a caller could mistake for an absolute value; [`crate::model::GrobTree::absolute_position`]
//! is the one function that produces an absolute value, and its name says so.

/// The size of a grob along one axis, in staff spaces, relative to its own reference point
/// (`docs/GLOSSARY.md`'s `reference point` entry) — never an absolute page position.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Extent {
    /// The extent toward the negative direction (left, or down) from the reference point, in
    /// staff spaces. Typically negative or zero, but not required to be — a grob can have a
    /// reference point outside its own visual extent.
    pub negative: f64,
    /// The extent toward the positive direction (right, or up) from the reference point, in
    /// staff spaces.
    pub positive: f64,
}

impl Extent {
    /// A zero-size extent exactly at the reference point.
    #[must_use]
    pub const fn zero() -> Self {
        Self {
            negative: 0.0,
            positive: 0.0,
        }
    }

    /// The extent's own length, in staff spaces — always non-negative for a well-formed extent
    /// (`positive >= negative`), but computed as given rather than asserted, since a malformed
    /// upstream value should degrade to a visible negative length rather than panic.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.positive - self.negative
    }

    /// Whether this extent has no length at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.length() <= 0.0
    }

    /// Whether `offset` (in staff spaces, relative to the same reference point) falls within this
    /// extent, inclusive of both ends.
    #[must_use]
    pub fn contains(&self, offset: f64) -> bool {
        offset >= self.negative && offset <= self.positive
    }

    /// The union of two extents relative to the *same* reference point — the smallest extent
    /// containing both. Used when composing a group's own extent from its children's, all already
    /// expressed relative to the group's reference point.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        Self {
            negative: self.negative.min(other.negative),
            positive: self.positive.max(other.positive),
        }
    }

    /// This extent composed with `origin` (a real, absolute coordinate along the **same** axis,
    /// e.g. [`crate::model::GrobTree::absolute_position`]'s `.0`), as `(min, max)` in that same
    /// coordinate space — for the horizontal axis, where increasing coordinate matches this type's
    /// own "positive means right" convention (this module's own doc).
    #[must_use]
    pub fn absolute_range_x(&self, origin: f64) -> (f64, f64) {
        (origin + self.negative, origin + self.positive)
    }

    /// As [`Self::absolute_range_x`], but for the **vertical** axis specifically — where this
    /// type's own "positive means up" convention (this module's own doc: LilyPond's own Y-extent
    /// convention, which this crate's raw probe read preserves rather than reinterprets) is the
    /// *opposite* sign of every absolute Y coordinate this crate holds, all in SVG's own Y-down
    /// space (`crate::model::GrobTree::apply_svg_positions`'s own doc). Composing the two without
    /// this negation — adding `positive` straight onto an SVG Y the way [`Self::absolute_range_x`]
    /// correctly does for X — silently flips the box: `origin + positive` moves *down* the page
    /// exactly as far as the glyph's real ink extends *up* it, which reads as "roughly the right
    /// size, subtly the wrong place" rather than an obvious break. Confirmed against a real build's
    /// own rendered `StaffSymbol` line positions and a `Clef`'s own reported extent: the
    /// un-negated composition places a treble clef's own reported box edge inside its own staff
    /// and overlapping the next one down; this negated version places it just above the staff and
    /// well clear of the next one — matching what is actually drawn. No prior test caught this: the
    /// only asymmetric-extent case ever exercised here was symmetric (`-0.5, 0.5`), which a sign
    /// flip cannot distinguish from the original.
    #[must_use]
    pub fn absolute_range_y(&self, origin: f64) -> (f64, f64) {
        (origin - self.positive, origin - self.negative)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn length_is_the_span_between_the_two_sides() {
        let extent = Extent {
            negative: -0.6,
            positive: 0.6,
        };
        assert!((extent.length() - 1.2).abs() < 1e-12);
    }

    #[test]
    fn contains_is_inclusive_of_both_ends() {
        let extent = Extent {
            negative: -1.0,
            positive: 1.0,
        };
        assert!(extent.contains(-1.0));
        assert!(extent.contains(1.0));
        assert!(extent.contains(0.0));
        assert!(!extent.contains(1.001));
    }

    #[test]
    fn union_takes_the_widest_of_each_side() {
        let a = Extent {
            negative: -1.0,
            positive: 0.5,
        };
        let b = Extent {
            negative: -0.2,
            positive: 2.0,
        };
        let union = a.union(&b);
        assert!((union.negative - -1.0).abs() < 1e-12);
        assert!((union.positive - 2.0).abs() < 1e-12);
    }

    #[test]
    fn zero_extent_is_empty() {
        assert!(Extent::zero().is_empty());
    }

    #[test]
    fn absolute_range_x_adds_directly_since_right_matches_increasing_x() {
        let extent = Extent {
            negative: -0.5,
            positive: 2.0,
        };
        assert_eq!(extent.absolute_range_x(10.0), (9.5, 12.0));
    }

    /// Regression test for the bug `absolute_range_y` fixes: verified against a real build's own
    /// `Clef` (asymmetric extent `-2.550..4.800`) and its `StaffSymbol`'s own real line positions
    /// — see this method's own doc for the full derivation. An extent with `positive != -negative`
    /// is the case a prior, only-ever-symmetric test (`-0.5, 0.5`) could never have caught.
    #[test]
    fn absolute_range_y_negates_since_up_is_the_opposite_of_increasing_svg_y() {
        let extent = Extent {
            negative: -2.550,
            positive: 4.800,
        };
        let (min, max) = extent.absolute_range_y(21.6356);
        assert!((min - 16.8356).abs() < 1e-9, "got min = {min}");
        assert!((max - 24.1856).abs() < 1e-9, "got max = {max}");
    }
}
