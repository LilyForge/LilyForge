// SPDX-License-Identifier: MIT OR Apache-2.0

//! Parsing LilyPond's SVG output and composing nested transforms.
//!
//! # The transform forms actually used, verified against real output
//!
//! `scm/lily/output-svg.scm` (LilyPond 2.26.0) emits exactly three transform forms:
//! `translate(x, y)`, `scale(sx, sy)`, and `rotate(angle, cx, cy)` — confirmed both by reading the
//! backend's own source (`(ly:format "<g transform=\"rotate(~4f, ~4f, ~4f)\">\n" ...)` and its
//! `scale`/`translate` siblings) and by grepping real SVG output from this corpus, which never
//! shows a bare `matrix(...)`. [`Affine2`] nonetheless implements general 2×3 affine composition,
//! not a special case for translation alone, so that a future backend change (or a `matrix()` this
//! corpus simply never happened to exercise) is not silently mishandled.

use crate::manifest::{GrobId, ProbeMoment, Rational, UNATTACHED_CONTEXT};

/// A 2D affine transform, `[a c e; b d f; 0 0 1]` in the standard SVG/PostScript convention:
/// `(x, y) -> (a*x + c*y + e, b*x + d*y + f)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Affine2 {
    /// Column-major `a`, `b`, `c`, `d`, `e`, `f` — SVG's own `matrix(a, b, c, d, e, f)` ordering.
    pub a: f64,
    /// See [`Affine2::a`].
    pub b: f64,
    /// See [`Affine2::a`].
    pub c: f64,
    /// See [`Affine2::a`].
    pub d: f64,
    /// The X translation.
    pub e: f64,
    /// The Y translation.
    pub f: f64,
}

impl Affine2 {
    /// The identity transform.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `translate(x, y)`.
    #[must_use]
    pub const fn translate(x: f64, y: f64) -> Self {
        Self {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: 1.0,
            e: x,
            f: y,
        }
    }

    /// `scale(x, y)`.
    #[must_use]
    pub const fn scale(x: f64, y: f64) -> Self {
        Self {
            a: x,
            b: 0.0,
            c: 0.0,
            d: y,
            e: 0.0,
            f: 0.0,
        }
    }

    /// `rotate(angle_degrees, cx, cy)`: rotation about `(cx, cy)`, matching SVG's own three-
    /// argument `rotate` exactly — decomposed here as translate-rotate-translate-back, still a
    /// single composed [`Affine2`].
    #[must_use]
    pub fn rotate_about(angle_degrees: f64, cx: f64, cy: f64) -> Self {
        let radians = angle_degrees.to_radians();
        let (sin, cos) = radians.sin_cos();
        let rotation = Self {
            a: cos,
            b: sin,
            c: -sin,
            d: cos,
            e: 0.0,
            f: 0.0,
        };
        Self::translate(cx, cy)
            .compose(&rotation)
            .compose(&Self::translate(-cx, -cy))
    }

    /// Compose `self` (applied second) with `other` (applied first): for a point `p`,
    /// `self.compose(&other).apply(p) == self.apply(other.apply(p))`. This is the order an SVG
    /// `transform="A B"` attribute means — `A` composed with `B` — and the order walking from a
    /// document's root down to a leaf element accumulates: each ancestor's `compose` wraps the
    /// transforms found further down.
    #[must_use]
    pub fn compose(&self, other: &Self) -> Self {
        Self {
            a: self.a * other.a + self.c * other.b,
            b: self.b * other.a + self.d * other.b,
            c: self.a * other.c + self.c * other.d,
            d: self.b * other.c + self.d * other.d,
            e: self.a * other.e + self.c * other.f + self.e,
            f: self.b * other.e + self.d * other.f + self.f,
        }
    }

    /// Apply this transform to a point.
    #[must_use]
    pub fn apply(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.a * x + self.c * y + self.e,
            self.b * x + self.d * y + self.f,
        )
    }
}

/// Parse an SVG `transform` attribute value — a whitespace-separated sequence of
/// `translate(...)`/`scale(...)`/`rotate(...)`/`matrix(...)` calls — into one composed
/// [`Affine2`], left to right (SVG's own composition order for a single attribute's function
/// list).
#[must_use]
#[allow(clippy::many_single_char_names)]
pub fn parse_transform_attr(value: &str) -> Affine2 {
    let mut result = Affine2::identity();
    let mut rest = value.trim();
    while let Some(open) = rest.find('(') {
        let name = rest[..open].trim();
        let Some(close) = rest[open..].find(')') else {
            break;
        };
        let args_str = &rest[open + 1..open + close];
        let args: Vec<f64> = args_str
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<f64>().ok())
            .collect();
        let piece = match name {
            "translate" => match args.as_slice() {
                [x, y] => Affine2::translate(*x, *y),
                [x] => Affine2::translate(*x, 0.0),
                _ => Affine2::identity(),
            },
            "scale" => match args.as_slice() {
                [x, y] => Affine2::scale(*x, *y),
                [x] => Affine2::scale(*x, *x),
                _ => Affine2::identity(),
            },
            "rotate" => match args.as_slice() {
                [angle, cx, cy] => Affine2::rotate_about(*angle, *cx, *cy),
                [angle] => Affine2::rotate_about(*angle, 0.0, 0.0),
                _ => Affine2::identity(),
            },
            "matrix" => match args.as_slice() {
                #[allow(clippy::many_single_char_names)]
                [a, b, c, d, e, f] => Affine2 {
                    a: *a,
                    b: *b,
                    c: *c,
                    d: *d,
                    e: *e,
                    f: *f,
                },
                _ => Affine2::identity(),
            },
            _ => Affine2::identity(),
        };
        result = result.compose(&piece);
        rest = rest[open + close + 1..].trim_start();
    }
    result
}

/// Reconstruct a [`GrobId`] from the five `data-grob-*` attributes the probe writes into
/// `output-attributes` (`docs/GROBLENS-PROBE.md`'s SVG-attribute grammar) — the exact inverse of
/// the Scheme side's own encoding in `xtask/src/command/gen_probe_core.scm`.
///
/// Returns `None` if any of the five attributes is missing or malformed — an element that is not
/// a probe-instrumented grob (ordinary SVG structure LilyPond emits regardless of instrumentation)
/// simply has none of these attributes, which is the overwhelmingly common `None` case.
#[must_use]
pub fn grob_id_from_attrs(
    grob_type: Option<&str>,
    ctx: Option<&str>,
    moment: Option<&str>,
    ordinal: Option<&str>,
    piece: Option<&str>,
) -> Option<GrobId> {
    let grob_type = grob_type?.to_owned();
    let context_path: Vec<String> = match ctx? {
        UNATTACHED_CONTEXT => vec![UNATTACHED_CONTEXT.to_owned()],
        joined => joined.split('/').map(str::to_owned).collect(),
    };
    let moment = parse_moment_attr(moment?)?;
    let ordinal: u32 = ordinal?.parse().ok()?;
    let piece = match piece? {
        "-" => None,
        digits => digits.parse::<u32>().ok(),
    };
    Some(GrobId {
        grob_type,
        context_path,
        moment,
        ordinal,
        piece,
    })
}

/// `"main-num/main-den;grace-num/grace-den"` -> [`ProbeMoment`], the inverse of
/// `lilyforge-moment-attr-string` in `xtask/src/command/gen_probe_core.scm`. `pub` (rather than
/// private to this module, as it was until `apps/lilyforge-cli`'s `grob query --moment` needed
/// it) so a CLI flag can accept the same wire-format moment string a manifest or an SVG
/// `data-grob-moment` attribute already uses, instead of inventing a second notation.
#[must_use]
pub fn parse_moment_attr(text: &str) -> Option<ProbeMoment> {
    let (main, grace) = text.split_once(';')?;
    let parse_one = |part: &str| -> Option<Rational> {
        let (num, den) = part.split_once('/')?;
        let num: i64 = num.parse().ok()?;
        let den: i64 = den.parse().ok()?;
        (den != 0).then(|| Rational::new(num, den))
    };
    Some(ProbeMoment {
        main: parse_one(main)?,
        grace: parse_one(grace)?,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn translate_then_scale_matches_hand_computed_coordinates() {
        // An outer translate(10, 20), an inner scale(2, 3): the point (1, 1) in the innermost
        // coordinate space lands at (10 + 2*1, 20 + 3*1) = (12, 23) in the outer space.
        let outer = Affine2::translate(10.0, 20.0);
        let inner = Affine2::scale(2.0, 3.0);
        let composed = outer.compose(&inner);
        assert_eq!(composed.apply(1.0, 1.0), (12.0, 23.0));
    }

    #[test]
    fn two_levels_of_nested_translate_add_hand_computed() {
        let outer = Affine2::translate(5.0, 5.0);
        let middle = Affine2::translate(2.0, 3.0);
        let composed = outer.compose(&middle);
        assert_eq!(composed.apply(0.0, 0.0), (7.0, 8.0));
    }

    #[test]
    fn rotate_90_about_origin_matches_hand_computed() {
        let rotate = Affine2::rotate_about(90.0, 0.0, 0.0);
        let (x, y) = rotate.apply(1.0, 0.0);
        assert!((x - 0.0).abs() < 1e-9, "{x}");
        assert!((y - 1.0).abs() < 1e-9, "{y}");
    }

    #[test]
    fn parse_transform_attr_reads_the_three_real_forms() {
        let t = parse_transform_attr("translate(1.5, 2.5)");
        assert_eq!(t.apply(0.0, 0.0), (1.5, 2.5));
        let s = parse_transform_attr("scale(2, 4)");
        assert_eq!(s.apply(1.0, 1.0), (2.0, 4.0));
        let combined = parse_transform_attr("translate(1, 1) scale(2, 2)");
        assert_eq!(combined.apply(1.0, 1.0), (3.0, 3.0));
    }

    #[test]
    fn grob_id_round_trips_through_the_attribute_encoding() {
        let id = grob_id_from_attrs(
            Some("NoteHead"),
            Some("Voice=one/Staff/Score.0"),
            Some("1/4;0/1"),
            Some("2"),
            Some("-"),
        )
        .unwrap();
        assert_eq!(id.grob_type, "NoteHead");
        assert_eq!(id.context_path, vec!["Voice=one", "Staff", "Score.0"]);
        assert_eq!(id.moment.main, Rational::new(1, 4));
        assert_eq!(id.ordinal, 2);
        assert_eq!(id.piece, None);
    }

    #[test]
    fn a_non_grob_element_with_no_data_attributes_yields_none() {
        assert!(grob_id_from_attrs(None, None, None, None, None).is_none());
    }
}
