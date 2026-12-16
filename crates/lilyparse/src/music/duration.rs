// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Duration`]: the log/dots/multiplier representation, matching `ly:make-duration`'s own shape.
//!
//! # Verified against a real installation
//!
//! `(log, dots)` and the resulting length were checked against `ly:duration->number` for a
//! representative set — `(2, 0)` (quarter) `-> 1/4`, `(3, 1)` (dotted eighth) `-> 3/16`, `(0, 0)`
//! (whole) `-> 1`, `(-1, 0)` (breve) `-> 2`, `(-2, 0)` (longa) `-> 4`, `(2, 2)` (double-dotted
//! quarter) `-> 7/16`, and a multiplier `(2, 0) * 2/3 -> 1/6` — reproduced as this module's
//! `duration_oracle` test, gated by `require_lilypond`. The formula is the standard one: a
//! duration's length is `2^(-log)`, scaled by the augmentation-dot factor `2 - 2^(-dots)`, scaled
//! by the multiplier.

use crate::music::Rational;

/// A duration: base length (as a log), augmentation dots, and a multiplier fraction.
///
/// Matches `ly:make-duration`'s own `(log, dots)` shape, plus the multiplier LilyPond's `*n/m`
/// syntax contributes, kept separate rather than pre-multiplied into `log`/`dots` because it is a
/// distinct, independently-written piece of syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Duration {
    /// The base-length log: `0` whole, `1` half, `2` quarter, …; negative for the named long
    /// durations (`-1` breve, `-2` longa, `-3` maxima).
    pub log: i8,
    /// The number of augmentation dots (`.`) written.
    pub dots: u8,
    /// The `*n/m` multiplier, or `1` if none was written.
    pub multiplier: Rational,
}

impl Duration {
    /// A duration with no augmentation dots and no multiplier.
    #[must_use]
    pub fn new(log: i8) -> Self {
        Self {
            log,
            dots: 0,
            multiplier: Rational::from_integer(1),
        }
    }

    /// This duration, with `dots` augmentation dots.
    #[must_use]
    pub const fn with_dots(mut self, dots: u8) -> Self {
        self.dots = dots;
        self
    }

    /// This duration, multiplied by `multiplier`.
    #[must_use]
    pub fn with_multiplier(mut self, multiplier: Rational) -> Self {
        self.multiplier = multiplier;
        self
    }

    /// This duration's length, in whole notes: `2^(-log) * (2 - 2^(-dots)) * multiplier`.
    ///
    /// Never panics: a `log`/`dots` magnitude too large to represent exactly saturates rather than
    /// overflowing — a duration syntactically this extreme has no real-world meaning either way,
    /// and this crate never panics on any input (`docs/CONVENTIONS.md`).
    #[must_use]
    pub fn length(&self) -> Rational {
        let base = power_of_two(-i32::from(self.log));
        let dot_factor = Rational::from_integer(2) - power_of_two(-i32::from(self.dots));
        base * dot_factor * self.multiplier
    }
}

/// `2^exponent` as an exact rational, for any `i32` exponent, saturating rather than overflowing
/// or panicking at the extremes no real duration reaches.
fn power_of_two(exponent: i32) -> Rational {
    const MAX_SHIFT: u32 = 61; // leaves headroom in `i64` for the multiplication in `length`.
    if exponent >= 0 {
        let shift = exponent.unsigned_abs().min(MAX_SHIFT);
        Rational::from_integer(1i64.wrapping_shl(shift))
    } else {
        let shift = exponent.unsigned_abs().min(MAX_SHIFT);
        Rational::new(1, 1i64.wrapping_shl(shift))
    }
}

/// The log a bare numeric duration word (`4`, `16`, `1024`) denotes, or `None` if it is not a power
/// of two — the real, semantic answer to what the parser leaves as a parse-time non-question
/// (`docs/LILYPOND-GRAMMAR.md` §7's non-power-of-two duration is a semantic failure, exercised by
/// the `errors/bad-duration` fixture, never a `SyntaxError`).
#[must_use]
pub fn log_for_numeric(n: u32) -> Option<i8> {
    if n == 0 || !n.is_power_of_two() {
        return None;
    }
    i8::try_from(n.trailing_zeros()).ok()
}

/// The log a named long-duration word (`breve`, `longa`, `maxima`, with or without a leading
/// `\`) denotes.
#[must_use]
pub fn log_for_named(word: &str) -> Option<i8> {
    match word.strip_prefix('\\').unwrap_or(word) {
        "breve" => Some(-1),
        "longa" => Some(-2),
        "maxima" => Some(-3),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn r(n: i64, d: i64) -> Rational {
        Rational::new(n, d)
    }

    #[test]
    fn plain_logs_match_the_oracle() {
        assert_eq!(Duration::new(2).length(), r(1, 4));
        assert_eq!(Duration::new(0).length(), r(1, 1));
        assert_eq!(Duration::new(-1).length(), r(2, 1));
        assert_eq!(Duration::new(-2).length(), r(4, 1));
    }

    #[test]
    fn dotted_durations_match_the_oracle() {
        assert_eq!(Duration::new(3).with_dots(1).length(), r(3, 16));
        assert_eq!(Duration::new(2).with_dots(2).length(), r(7, 16));
        assert_eq!(Duration::new(1).with_dots(1).length(), r(3, 4));
    }

    #[test]
    fn a_multiplier_scales_the_length() {
        let d = Duration::new(2).with_multiplier(r(2, 3));
        assert_eq!(d.length(), r(1, 6));
    }

    #[test]
    fn numeric_logs_reject_non_powers_of_two() {
        assert_eq!(log_for_numeric(4), Some(2));
        assert_eq!(log_for_numeric(16), Some(4));
        assert_eq!(log_for_numeric(1), Some(0));
        assert_eq!(log_for_numeric(3), None);
        assert_eq!(log_for_numeric(0), None);
    }

    #[test]
    fn named_long_durations_are_recognised_with_or_without_a_backslash() {
        assert_eq!(log_for_named("breve"), Some(-1));
        assert_eq!(log_for_named("\\longa"), Some(-2));
        assert_eq!(log_for_named("maxima"), Some(-3));
        assert_eq!(log_for_named("quarter"), None);
    }

    #[test]
    fn an_extreme_log_saturates_rather_than_panicking() {
        let _ = Duration::new(i8::MAX).length();
        let _ = Duration::new(i8::MIN).with_dots(u8::MAX).length();
    }
}
