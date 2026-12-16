// SPDX-License-Identifier: MIT OR Apache-2.0

//! `\relative`'s own nearest-pitch octave convention, made concrete for the relative↔absolute
//! conversion refactoring.
//!
//! # Verified against a real installation, not a textbook interval rule
//!
//! The natural first guess — "pick whichever octave puts the target pitch within a tritone
//! (6 semitones) of the previous one, and something reasonable at the exact tritone" — is wrong
//! for LilyPond, and wrong in a way that matters: at an augmented fourth / diminished fifth
//! (`c` to `fis`, or `c` to `ges`), a *chromatic* nearest-pitch rule has a genuine tie (both
//! candidate octaves are exactly 6 semitones away), forcing an arbitrary tie-break. LilyPond's
//! actual rule, confirmed against `lilypond` 2.26.0 with `-dno-point-and-click` and
//! `\displayLilyMusic` (see `crates/lilyparse/tests/relative_pitch_oracle.rs` for the reproducible
//! probe), operates on **diatonic letter distance**, not semitones — and because there are seven
//! letters, that distance never ties:
//!
//! ```text
//! musA = \relative c' { c fis }   =>  \absolute { c'4 fis'4 }   -- fis placed a 4th above c'
//! musB = \relative c' { c ges }   =>  \absolute { c'4 ges4  }   -- ges placed a 4th below c'
//! ```
//! `fis` and `ges` are the same six-semitone distance from `c'` in *either* direction, yet
//! LilyPond places them in different octaves — because the diatonic step from `c` (notename `0`)
//! to `f`/`g` (notename `3`/`4`) is not itself ambiguous, only their pitch-class enharmonic
//! spelling would be under a semitone-counting rule. The rule actually implemented is: take the
//! target notename's distance from the previous notename modulo seven letters, canonicalised to
//! the range `-3..=3` (never `-3` *and* `3` at once — seven is odd, so exactly one representative
//! is strictly closer), and place the octave that distance away from the previous pitch. Verified
//! for every one-step interval class (`crates/lilyparse/tests/relative_pitch_oracle.rs`:
//! ascending/descending 2nd, 3rd, 4th, 5th, 6th, 7th, both plain and altered) and for a chain of
//! consecutive ascending fourths (the case that makes "nearest to the immediately preceding note,
//! not to any earlier reference" observable), all against the real binary — never assumed from
//! written documentation alone, per `docs/CONVENTIONS.md`'s empirical-verification discipline.

use crate::music::{Pitch, Rational};

/// The diatonic octave [`Pitch::octave`] LilyPond's `\relative` places `target_notename` in,
/// given the immediately preceding resolved pitch — before any octave marks (`'`/`,`) written on
/// the target note itself are applied (those simply add to this value, exactly as they do in
/// absolute-mode parsing; see [`resolve_relative_pitch`]).
///
/// `target_notename` is `0..=6` (`c`..`b`), matching [`Pitch::notename`]. Never panics: every
/// diatonic-step computation here is bounded (`-3..=3`), regardless of how large `previous.octave`
/// is.
#[must_use]
pub fn nearest_octave(previous: Pitch, target_notename: i32) -> i32 {
    debug_assert!((0..7).contains(&target_notename), "notename out of 0..=6");
    // The two candidate steps a letter distance of `diff` (0..=6) away could mean: `diff` itself
    // (moving forward that many letters) or `diff - 7` (the same letter, one octave the other
    // way). Since 7 is odd, exactly one has the smaller magnitude — see the module documentation
    // for why this specific tie never happening is the empirical finding that matters here.
    let diff = (target_notename - previous.notename).rem_euclid(7);
    let step = if diff <= 3 { diff } else { diff - 7 };
    let absolute_step = previous.octave * 7 + previous.notename + step;
    absolute_step.div_euclid(7)
}

/// Resolve one `\relative`-mode note to its absolute [`Pitch`], given the previous note's already-
/// resolved absolute pitch (or the `\relative` block's own starting reference pitch, for the first
/// note), the target's notename and alteration (from [`crate::music::resolve_pitch`] on its bare
/// spelling), and the net octave marks written on it (`'` count minus `,` count — `0` for a note
/// written with none, which is the common case in idiomatic relative-mode input).
#[must_use]
pub fn resolve_relative_pitch(
    previous: Pitch,
    target_notename: i32,
    alteration: Rational,
    octave_marks: i32,
) -> Pitch {
    Pitch {
        octave: nearest_octave(previous, target_notename) + octave_marks,
        notename: target_notename,
        alteration,
    }
}

/// The inverse of [`resolve_relative_pitch`]: given the previous resolved pitch and a `target`
/// absolute pitch to reach, the net octave marks (`'`/`,` count, signed — `0` meaning none needed)
/// a `\relative`-mode note naming `target`'s notename would need to write, on top of the nearest-
/// octave guess, so that `\relative` resolves it back to exactly `target`.
///
/// For `lilyls`'s absolute→relative conversion code action: converting a note already written in
/// absolute notation into idiomatic relative-mode input means keeping its notename and alteration
/// as written and reducing its octave marks to only the delta the nearest- octave guess does not
/// already cover — often `0`, which is exactly why relative-mode input reads as mostly bare note
/// names.
#[must_use]
pub fn octave_marks_for_relative(previous: Pitch, target: Pitch) -> i32 {
    target.octave - nearest_octave(previous, target.notename)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pitch(octave: i32, notename: i32) -> Pitch {
        Pitch {
            octave,
            notename,
            alteration: Rational::from_integer(0),
        }
    }

    /// Reproduces `\relative c' { c f b e a d g c }`'s real output
    /// (`\absolute { c'4 f'4 b'4 e''4 a''4 d'''4 g'''4 c''''4 }`, crate octave numbering shifted by
    /// one from LilyPond's own apostrophe count since `c` unmarked is octave `-1` here) — a chain
    /// of consecutive ascending fourths, each resolved only against its immediate predecessor.
    #[test]
    fn a_chain_of_ascending_fourths_climbs_one_octave_group_at_a_time() {
        let start = pitch(0, 0); // c'
        let note_f = resolve_relative_pitch(start, 3, Rational::from_integer(0), 0);
        assert_eq!(note_f, pitch(0, 3)); // f'
        let note_b = resolve_relative_pitch(note_f, 6, Rational::from_integer(0), 0);
        assert_eq!(note_b, pitch(0, 6)); // b'
        let note_e = resolve_relative_pitch(note_b, 2, Rational::from_integer(0), 0);
        assert_eq!(note_e, pitch(1, 2)); // e''
        let note_a = resolve_relative_pitch(note_e, 5, Rational::from_integer(0), 0);
        assert_eq!(note_a, pitch(1, 5)); // a''
        let note_d = resolve_relative_pitch(note_a, 1, Rational::from_integer(0), 0);
        assert_eq!(note_d, pitch(2, 1)); // d'''
        let note_g = resolve_relative_pitch(note_d, 4, Rational::from_integer(0), 0);
        assert_eq!(note_g, pitch(2, 4)); // g'''
        let note_c = resolve_relative_pitch(note_g, 0, Rational::from_integer(0), 0);
        assert_eq!(note_c, pitch(3, 0)); // c'''' — a 4th above g''', per the oracle
    }

    /// The augmented-4th / diminished-5th pair from the module documentation: a chromatic
    /// nearest-pitch rule ties here (both candidates are 6 semitones away); LilyPond's diatonic
    /// rule does not.
    #[test]
    fn fis_and_ges_from_c_resolve_to_opposite_octaves_despite_equal_chromatic_distance() {
        let start = pitch(0, 0); // c'
        let fis = resolve_relative_pitch(start, 3, Rational::new(1, 2), 0);
        assert_eq!(fis.octave, 0); // fis' — a 4th above
        let ges = resolve_relative_pitch(start, 4, Rational::new(-1, 2), 0);
        assert_eq!(ges.octave, -1); // ges — a 4th below
    }

    #[test]
    fn octave_marks_add_on_top_of_the_nearest_octave() {
        let start = pitch(0, 0); // c'
        let f_up_one_more = resolve_relative_pitch(start, 3, Rational::from_integer(0), 1);
        assert_eq!(f_up_one_more, pitch(1, 3)); // f''
        let f_down_one = resolve_relative_pitch(start, 3, Rational::from_integer(0), -1);
        assert_eq!(f_down_one, pitch(-1, 3)); // f
    }

    #[test]
    fn every_interval_class_matches_the_diatonic_distance_no_matter_the_starting_octave() {
        let start = pitch(5, 2); // an arbitrary starting point, e above middle-ish
        for target_notename in 0..7 {
            let resolved =
                resolve_relative_pitch(start, target_notename, Rational::from_integer(0), 0);
            let diff = (target_notename - start.notename).rem_euclid(7);
            let step = if diff <= 3 { diff } else { diff - 7 };
            // The absolute diatonic-step delta must match `step` exactly, and `step`'s magnitude
            // must never exceed 3 — the empirical finding that a diatonic distance never ties.
            assert!(step.abs() <= 3);
            let delta = (resolved.octave - start.octave) * 7 + (resolved.notename - start.notename);
            assert_eq!(delta, step, "notename {target_notename} from {start:?}");
        }
    }

    #[test]
    fn octave_marks_for_relative_round_trips_through_resolve_relative_pitch() {
        // A representative spread of `(previous, target)` pairs, including targets far enough
        // from `previous` that a naive implementation would need several octave marks.
        let cases = [
            (pitch(0, 0), pitch(0, 0)),  // c' -> c' : 0 marks
            (pitch(0, 0), pitch(3, 0)),  // c' -> c'''' : several marks up
            (pitch(0, 0), pitch(-3, 0)), // c' -> c,, : several marks down
            (pitch(2, 4), pitch(-1, 1)), // arbitrary
            (pitch(-1, 6), pitch(4, 2)), // arbitrary, large span
        ];
        for (previous, target) in cases {
            let marks = octave_marks_for_relative(previous, target);
            let reconstructed =
                resolve_relative_pitch(previous, target.notename, target.alteration, marks);
            assert_eq!(
                reconstructed, target,
                "previous={previous:?} target={target:?} marks={marks}"
            );
        }
    }
}
