// SPDX-License-Identifier: MIT OR Apache-2.0

//! Coordinate spaces, and the measured staff-space→point→SVG-unit chain.
//!
//! # The chain, and where each factor is applied
//!
//! The chain, measured directly against real LilyPond 2.26.0 SVG output (`docs/GROBLENS-PROBE.md`
//! §9):
//!
//! - **The SVG `viewBox` unit is staff-space itself, at 1:1** — [`StaffSize::staff_space_to_svg_units`]
//!   is therefore the identity function on the numeric value, regardless of staff size.
//! - **1 staff-space = 5 points (the *TeX* point, 1/72.27 inch) at the default global staff
//!   size**, and this ratio scales linearly with `#(set-global-staff-size N)` — never hard-coded
//!   as a universal constant here; [`StaffSize`] is always constructed from a specific build's own
//!   recorded staff size.
//! - **Screen pixels are a further, purely presentational factor** — the viewer's zoom times the
//!   display's own device pixel ratio — applied on top of the point conversion by
//!   [`to_screen_pixels`], which takes both as explicit parameters rather than holding either.

/// A length in staff spaces — LilyPond's fundamental, staff-size-independent unit
/// (`docs/GLOSSARY.md`'s `staff space` entry). Almost every raw measurement this crate's `model`
/// module works with arrives in this unit.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct StaffSpace(pub f64);

/// A length in TeX points (1/72.27 inch) — LilyPond's own internal physical unit, **not** the
/// PostScript "big point" (1/72 inch). See the module documentation for the measurement that found
/// this distinction matters: a PostScript-point conversion is a real, easy mistake that is silently
/// close enough to pass a casual eyeball check and wrong under measurement.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct Point(pub f64);

/// A length in SVG user units — the `viewBox` coordinate space a rendered page's SVG document
/// uses. Measured to be staff-space itself, 1:1, independent of staff size.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Default)]
pub struct SvgUnit(pub f64);

/// One TeX point, in inches — `1/72.27`, the constant LilyPond's internal unit system was measured
/// against (as opposed to the PostScript "big point", `1/72`).
const TEX_POINT_PER_INCH: f64 = 72.27;

/// The CSS reference pixel, in inches — `1/96`, the definition every modern browser uses for
/// `px` at 100% zoom on a nominal-density display (CSS Values and Units Module, §5.2). This is
/// the fixed point [`to_screen_pixels`] converts a physical [`Point`] value through before
/// applying the caller's own zoom and device pixel ratio.
const CSS_PIXEL_PER_INCH: f64 = 96.0;

/// The effective staff size of one build: the number of points one staff space measures, read
/// from that build's own manifest header — **never** assumed to be the common-case default, even
/// though 5pt-at-default is worth knowing as the value a reader will see most often.
///
/// # Precision
///
/// Every conversion here is a single `f64` multiplication — no accumulation, so no error bound
/// beyond `f64`'s own ~15-17 significant decimal digits applies to a single call. Composing many
/// [`Point`] values (for example along a deep parent chain, in `crate::model`) accumulates the
/// usual `f64` addition error, measured in that module's own documentation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StaffSize(f64);

impl StaffSize {
    /// The points-per-staff-space ratio at LilyPond's default global staff size (20pt), measured
    /// directly against real output — see the module documentation. Used only as the honest,
    /// clearly-logged fallback in [`StaffSize::from_header_value`] for a manifest written before
    /// probe-version 2 carried the real value; never assumed for a manifest that does carry one.
    pub const DEFAULT_POINTS_PER_STAFF_SPACE: f64 = 5.0;

    /// Construct from an already-known points-per-staff-space ratio.
    #[must_use]
    pub fn from_points_per_staff_space(points: f64) -> Self {
        Self(points)
    }

    /// Construct from a manifest header's own [`crate::manifest::ManifestHeader::staff_space_points`],
    /// falling back to [`StaffSize::DEFAULT_POINTS_PER_STAFF_SPACE`] — with a logged warning, per
    /// this crate's error-handling discipline of never silently guessing — when `None` (a
    /// probe-version-1 manifest, predating this field; see `docs/GROBLENS-PROBE.md` §9.1).
    #[must_use]
    pub fn from_header_value(staff_space_points: Option<f64>) -> Self {
        let Some(points) = staff_space_points else {
            tracing::warn!(
                "manifest header carries no staff-space-points (a probe-version-1 manifest); \
                 assuming the default {} pt/staff-space, which is wrong for a build that set a \
                 non-default global staff size",
                Self::DEFAULT_POINTS_PER_STAFF_SPACE
            );
            return Self(Self::DEFAULT_POINTS_PER_STAFF_SPACE);
        };
        Self(points)
    }

    /// The raw points-per-staff-space ratio this value was constructed with.
    #[must_use]
    pub fn points_per_staff_space(&self) -> f64 {
        self.0
    }

    /// Convert a staff-space length to TeX points, at this build's own staff size.
    #[must_use]
    pub fn staff_space_to_points(&self, s: StaffSpace) -> Point {
        Point(s.0 * self.0)
    }

    /// Convert a staff-space length to SVG user units — the identity function on the numeric
    /// value at *any* staff size, per the module documentation's measured 1:1 finding.
    #[must_use]
    pub fn staff_space_to_svg_units(&self, s: StaffSpace) -> SvgUnit {
        SvgUnit(s.0)
    }

    /// Convert a point length back to staff spaces, at this build's own staff size.
    #[must_use]
    pub fn points_to_staff_space(&self, p: Point) -> StaffSpace {
        if self.0 == 0.0 {
            StaffSpace(0.0)
        } else {
            StaffSpace(p.0 / self.0)
        }
    }
}

/// One TeX point in CSS reference pixels — the fixed conversion `to_screen_pixels` applies before
/// the caller's own zoom and device pixel ratio: `(CSS_PIXEL_PER_INCH / TEX_POINT_PER_INCH)`.
const CSS_PIXELS_PER_TEX_POINT: f64 = CSS_PIXEL_PER_INCH / TEX_POINT_PER_INCH;

/// The one place the presentational, viewer-specific scale factor is applied — a physical [`Point`]
/// value, the viewer's own zoom level, and the display's own device pixel ratio, none of which this
/// function holds as state — "not the current zoom, only a given zoom": trivially testable,
/// trivially reusable by any caller.
#[must_use]
pub fn to_screen_pixels(points: Point, zoom: f64, device_pixel_ratio: f64) -> f64 {
    points.0 * CSS_PIXELS_PER_TEX_POINT * zoom * device_pixel_ratio
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn default_staff_size_converts_one_staff_space_to_five_points() {
        let size = StaffSize::from_points_per_staff_space(5.0);
        let points = size.staff_space_to_points(StaffSpace(1.0));
        assert!((points.0 - 5.0).abs() < 1e-9, "{points:?}");
    }

    #[test]
    fn a_non_default_staff_size_scales_linearly() {
        // #(set-global-staff-size 16) measured 4.0 pt/staff-space directly (docs/GROBLENS-PROBE.md §9.1).
        let size = StaffSize::from_points_per_staff_space(4.0);
        let points = size.staff_space_to_points(StaffSpace(2.5));
        assert!((points.0 - 10.0).abs() < 1e-9, "{points:?}");
    }

    #[test]
    fn staff_space_to_svg_units_is_identity_at_any_staff_size() {
        for pt_per_ss in [3.0, 4.0, 5.0, 7.5] {
            let size = StaffSize::from_points_per_staff_space(pt_per_ss);
            let svg = size.staff_space_to_svg_units(StaffSpace(2.0));
            assert!((svg.0 - 2.0).abs() < 1e-12, "{svg:?} at {pt_per_ss}pt/ss");
        }
    }

    #[test]
    fn missing_header_value_falls_back_to_the_documented_default() {
        let size = StaffSize::from_header_value(None);
        assert!(
            (size.points_per_staff_space() - StaffSize::DEFAULT_POINTS_PER_STAFF_SPACE).abs()
                < 1e-12
        );
    }

    #[test]
    fn present_header_value_is_used_verbatim() {
        let size = StaffSize::from_header_value(Some(3.0));
        assert!((size.points_per_staff_space() - 3.0).abs() < 1e-12);
    }

    #[test]
    fn points_to_staff_space_is_the_inverse_conversion() {
        let size = StaffSize::from_points_per_staff_space(5.0);
        let round_tripped = size.points_to_staff_space(size.staff_space_to_points(StaffSpace(3.4)));
        assert!((round_tripped.0 - 3.4).abs() < 1e-9, "{round_tripped:?}");
    }

    #[test]
    fn to_screen_pixels_applies_zoom_and_device_pixel_ratio_on_top_of_the_point_conversion() {
        // 1pt = 96/72.27 px ≈ 1.32847 px at 1x zoom, 1x device pixel ratio.
        let px = to_screen_pixels(Point(1.0), 1.0, 1.0);
        assert!((px - (96.0 / 72.27)).abs() < 1e-9, "{px}");

        // Doubling either factor doubles the result; this function holds no state of its own.
        let zoomed = to_screen_pixels(Point(1.0), 2.0, 1.0);
        assert!((zoomed - px * 2.0).abs() < 1e-9);
        let hidpi = to_screen_pixels(Point(1.0), 1.0, 2.0);
        assert!((hidpi - px * 2.0).abs() < 1e-9);
    }

    #[test]
    fn a_hundred_transform_deep_composition_s_accumulated_error_is_bounded() {
        // Compose 100 successive staff-space-to-points conversions the way a deep parent chain
        // would (crate::model::GrobTree::absolute_position) and confirm the accumulated `f64`
        // rounding error stays far below any visually meaningful threshold (a small fraction of
        // one SVG unit). This documents the bound the design asks for rather than merely asserting it.
        let size = StaffSize::from_points_per_staff_space(5.0);
        let mut accumulated = Point(0.0);
        for _ in 0..100 {
            let step = size.staff_space_to_points(StaffSpace(0.1));
            accumulated = Point(accumulated.0 + step.0);
        }
        let expected = 100.0 * 0.1 * 5.0;
        assert!(
            (accumulated.0 - expected).abs() < 1e-9,
            "accumulated error {} exceeds the documented bound",
            (accumulated.0 - expected).abs()
        );
    }
}
