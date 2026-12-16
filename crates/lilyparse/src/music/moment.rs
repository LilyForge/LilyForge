// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`Moment`]: an exact rational point in musical time, with its grace component.
//!
//! # The resolved `docs/GLOSSARY.md` finding
//!
//! `docs/GLOSSARY.md`'s `moment` entry carried a `TO VERIFY` marker asking whether comparison is
//! lexicographic (main part first) and whether the grace component is always non-positive. Measured
//! directly against a real LilyPond 2.26.0's `ly:moment<?`, `ly:moment-main`, `ly:moment-grace` and
//! `ly:make-moment` (reproduced as this module's `moment_oracle` test suite, gated by
//! `require_lilypond`, and in the crate's differential test corpus):
//!
//! - **Comparison is lexicographic, main part first.** `(main 1/4, grace -1/2)` sorts *after*
//!   `(main 1/8, grace 0)`, even though the "real total time" `1/4 - 1/2 = -1/4` is less than
//!   `1/8` — the main part is compared first, in full, before the grace part is ever consulted.
//!   `#[derive(Ord)]` on a struct with `main` declared before `grace` gives exactly this ordering
//!   for free, which is why [`Moment`] derives it rather than implementing `Ord` by hand.
//! - **Grace is negative in every real, in-context measurement**: probing `measurePosition` from
//!   inside a real `\grace { d16 }` block gives `grace=-1/16` immediately before the grace note and
//!   `grace=0` at the main note that follows it.
//! - **This is a convention the engine's own code honours, not an invariant the constructor
//!   enforces.** `ly:make-moment`'s two-rational convenience form actively rejects a positive grace
//!   argument (with a confusing, mis-attributed error blaming the *first* argument), while its
//!   four-integer form accepts one without complaint — and LilyPond's own `\afterGrace`
//!   (`ly:music-functions-init.ly`) achieves "grace notes after the beat" not by constructing a
//!   moment with positive grace, but by shifting the surrounding timeline forward with an ordinary
//!   `\skip`. Two independent constructors disagreeing, and the engine's own "after" grace feature
//!   avoiding positive grace entirely, is evidence for a convention rather than a hard invariant.
//!   This module therefore does not forbid a positive `grace` at the type level (the four-integer
//!   form proves one is at least constructible and orders correctly without misbehaving), but
//!   nothing in this crate's own duration/grace-note arithmetic ever constructs one.

use crate::music::Rational;

/// An exact rational point in musical time: a main position plus a grace-note offset.
///
/// `Copy`, small (two `i64` pairs), and totally ordered — see this module's documentation for why
/// the derived `Ord` is exactly the semantics a real LilyPond exhibits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Moment {
    /// The main position: real musical time elapsed since the start of the compilation unit's
    /// current timeline.
    pub main: Rational,
    /// The grace-note offset: non-positive in every real, in-context measurement (see this
    /// module's documentation), zero outside a grace sequence.
    pub grace: Rational,
}

impl Moment {
    /// The moment at the very start of a timeline: `main = 0`, `grace = 0`.
    #[must_use]
    pub fn zero() -> Self {
        Self {
            main: Rational::from_integer(0),
            grace: Rational::from_integer(0),
        }
    }

    /// A moment with no grace offset — the ordinary case outside a `\grace` block.
    #[must_use]
    pub fn from_main(main: Rational) -> Self {
        Self {
            main,
            grace: Rational::from_integer(0),
        }
    }

    /// Advance past `length` of real, non-grace music: the main part moves forward and the grace
    /// offset resets to zero, since there is no grace sequence pending once real time has advanced.
    #[must_use]
    pub fn advance_main(self, length: Rational) -> Self {
        Self {
            main: self.main + length,
            grace: Rational::from_integer(0),
        }
    }

    /// Advance within a grace sequence by `length`: the main part is unchanged and the grace
    /// offset moves toward zero. The caller is responsible for starting a grace sequence at
    /// `grace = -(total length of the sequence)`, per this module's documentation.
    #[must_use]
    pub fn advance_grace(self, length: Rational) -> Self {
        Self {
            main: self.main,
            grace: self.grace + length,
        }
    }

    /// The moment `total_grace_length` before this one, on the grace axis — the starting position
    /// of a grace sequence of that total length attached to this (necessarily non-grace) moment.
    #[must_use]
    pub fn before_grace(self, total_grace_length: Rational) -> Self {
        Self {
            main: self.main,
            grace: self.grace - total_grace_length,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn r(n: i64, d: i64) -> Rational {
        Rational::new(n, d)
    }

    /// The disagreeing case: reproduces the first oracle probe without needing a real LilyPond,
    /// since it is exercising this crate's own `Ord`, not the real engine — the real-engine
    /// agreement is `moment_oracle`'s job.
    #[test]
    fn comparison_is_lexicographic_on_main_first_not_on_real_total_time() {
        let m3 = Moment {
            main: r(1, 4),
            grace: r(-1, 2),
        };
        let m4 = Moment {
            main: r(1, 8),
            grace: r(0, 1),
        };
        // "Real total time" would put m3 (-1/4) before m4 (1/8); lexicographic-by-main disagrees.
        assert!(m4 < m3, "m4 (main 1/8) must sort before m3 (main 1/4)");
        assert!(m3 >= m4);
    }

    #[test]
    fn same_main_part_orders_by_grace() {
        let earlier = Moment {
            main: r(1, 4),
            grace: r(-1, 16),
        };
        let later = Moment {
            main: r(1, 4),
            grace: r(0, 1),
        };
        assert!(earlier < later);
    }

    #[test]
    fn a_grace_sequence_starts_negative_and_reaches_zero_at_the_main_note() {
        let main_moment = Moment::from_main(r(0, 1));
        let total_grace = r(1, 16);
        let before = main_moment.before_grace(total_grace);
        assert_eq!(before.grace, r(-1, 16));
        let after = before.advance_grace(total_grace);
        assert_eq!(after, main_moment);
    }

    #[test]
    fn advancing_main_resets_any_grace_offset() {
        let mid_grace = Moment {
            main: r(0, 1),
            grace: r(-1, 32),
        };
        let advanced = mid_grace.advance_main(r(1, 4));
        assert_eq!(advanced, Moment::from_main(r(1, 4)));
    }
}
