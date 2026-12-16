// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pitch arithmetic for [`crate::transform`]: intervals, transposition, enharmonic respelling, and
//! the reverse of [`crate::music::resolve_pitch`] — which word a language spells a pitch with.
//!
//! # LilyPond's own rule, not a keyboard's
//!
//! `\transpose from to` moves every pitch by the interval `from → to` *as spelled*: the notename
//! moves by the diatonic step between the two, and the alteration absorbs whatever semitone
//! difference is left. `\transpose c es { c d e }` is `{ es f g }`, never `{ dis f g }`, and
//! `\transpose c es, { cis' d }` is `{ e f, }` — both observed with `\displayLilyMusic` against
//! LilyPond 2.26.0 and pinned as tests below. [`transpose`] implements exactly that, so a
//! transformation that claims to do what `\transpose` does can be verified against it.

use crate::builtins::schema::PitchNameTable;
use crate::music::{Pitch, Rational};

/// The semitones above `c` of each natural notename, `c` to `b`.
const NATURAL_SEMITONES: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];

/// An interval, as `\transpose` understands one: a diatonic step count and a semitone count.
///
/// Built from two pitches ([`Interval::between`]) or from a conventional name
/// ([`Interval::parse_name`]). Both counts are signed and may exceed an octave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Interval {
    /// Diatonic steps: `0` a unison, `2` a third, `7` an octave, negative downwards.
    pub steps: i32,
    /// Semitones, in whole-tone halves of [`Pitch::alteration`]'s unit: `4` a major third.
    pub semitones: Rational,
}

impl Interval {
    /// The interval that takes `from` to `to` — `\transpose from to`'s own interval.
    #[must_use]
    pub fn between(from: Pitch, to: Pitch) -> Self {
        Self {
            steps: diatonic_index(to) - diatonic_index(from),
            semitones: semitones(to) - semitones(from),
        }
    }

    /// Parse a conventional interval name: an optional `+`/`-` direction, a quality — `P`
    /// perfect, `M` major, `m` minor, `A` augmented, `d` diminished — and a number `1`–`15`
    /// (`M3`, `-m2`, `P8`, `+A4`). Returns `None` for a name that is not an interval, including
    /// a quality the number does not take (`P3`, `M5`).
    #[must_use]
    pub fn parse_name(name: &str) -> Option<Self> {
        let (sign, rest) = match name.strip_prefix('-') {
            Some(rest) => (-1, rest),
            None => (1, name.strip_prefix('+').unwrap_or(name)),
        };
        let mut chars = rest.chars();
        let quality = chars.next()?;
        let number: i32 = chars.as_str().parse().ok()?;
        if !(1..=15).contains(&number) {
            return None;
        }
        let steps = number - 1;
        let octaves = steps.div_euclid(7);
        let simple = usize::try_from(steps.rem_euclid(7)).ok()?;
        let natural = NATURAL_SEMITONES[simple] + 12 * i64::from(octaves);
        let perfect = matches!(simple, 0 | 3 | 4);
        let offset = match (quality, perfect) {
            ('P', true) | ('M', false) => 0,
            ('m', false) | ('d', true) => -1,
            ('A', _) => 1,
            ('d', false) => -2,
            _ => return None,
        };
        let semitones = natural + offset;
        Some(Self {
            steps: sign * steps,
            semitones: Rational::from_integer(i64::from(sign) * semitones),
        })
    }

    /// The same interval in the opposite direction.
    #[must_use]
    pub fn inverted(self) -> Self {
        Self {
            steps: -self.steps,
            semitones: -self.semitones,
        }
    }
}

/// A pitch's absolute diatonic index: `7 * octave + notename`.
#[must_use]
pub fn diatonic_index(pitch: Pitch) -> i32 {
    pitch.octave * 7 + pitch.notename
}

/// A pitch's absolute height in semitones above middle-C's octave origin (`c` unmarked, octave
/// `-1`, is `-12`), counting the alteration: `cis'` is `1`, `ces'` is `-1`.
#[must_use]
pub fn semitones(pitch: Pitch) -> Rational {
    let index = usize::try_from(pitch.notename.rem_euclid(7)).unwrap_or(0);
    let natural = NATURAL_SEMITONES[index] + 12 * i64::from(pitch.octave);
    Rational::from_integer(natural) + pitch.alteration * Rational::from_integer(2)
}

/// `pitch` moved by `interval`, spelled the way `\transpose` spells it.
#[must_use]
pub fn transpose(pitch: Pitch, interval: Interval) -> Pitch {
    let index = diatonic_index(pitch) + interval.steps;
    with_index_and_height(index, semitones(pitch) + interval.semitones)
}

/// The pitch at diatonic `index` whose alteration makes it sound at `height` semitones.
fn with_index_and_height(index: i32, height: Rational) -> Pitch {
    let octave = index.div_euclid(7);
    let notename = index.rem_euclid(7);
    let natural = Pitch {
        octave,
        notename,
        alteration: Rational::from_integer(0),
    };
    Pitch {
        octave,
        notename,
        alteration: (height - semitones(natural)) / Rational::from_integer(2),
    }
}

/// How [`respell`] chooses among the spellings of one sounding pitch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SpellingPolicy {
    /// A natural where one exists, otherwise a sharp: `des` → `cis`, `eis` → `f`.
    Sharps,
    /// A natural where one exists, otherwise a flat: `cis` → `des`, `ces` → `b`.
    Flats,
    /// Remove only what is awkward — double accidentals and the four naturals written with an
    /// accidental (`eis`, `fes`, `his`/`bis`, `ces`) — keeping every other spelling as written.
    Simplest,
}

/// `pitch` respelled under `policy`, sounding at exactly the same height.
///
/// Quarter-tone alterations are returned unchanged: none of the three policies says which
/// neighbour a quarter tone belongs to, and guessing would be a policy nobody chose.
#[must_use]
pub fn respell(pitch: Pitch, policy: SpellingPolicy) -> Pitch {
    let half = Rational::new(1, 2);
    let doubled = pitch.alteration * Rational::from_integer(2);
    if !doubled.is_integer() {
        return pitch;
    }
    let height = semitones(pitch);
    let candidates =
        [-1, 0, 1].map(|delta| with_index_and_height(diatonic_index(pitch) + delta, height));
    let natural = candidates
        .iter()
        .copied()
        .find(|candidate| candidate.alteration == Rational::from_integer(0));
    match policy {
        SpellingPolicy::Sharps => natural.unwrap_or_else(|| {
            candidates
                .iter()
                .copied()
                .find(|candidate| candidate.alteration == half)
                .unwrap_or(pitch)
        }),
        SpellingPolicy::Flats => natural.unwrap_or_else(|| {
            candidates
                .iter()
                .copied()
                .find(|candidate| candidate.alteration == -half)
                .unwrap_or(pitch)
        }),
        SpellingPolicy::Simplest => {
            let size = magnitude(pitch.alteration);
            if size > half {
                return natural.unwrap_or_else(|| {
                    candidates
                        .iter()
                        .copied()
                        .find(|candidate| magnitude(candidate.alteration) == half)
                        .unwrap_or(pitch)
                });
            }
            if size == half {
                if let Some(natural) = natural {
                    return natural;
                }
            }
            pitch
        }
    }
}

fn magnitude(value: Rational) -> Rational {
    if value < Rational::from_integer(0) {
        -value
    } else {
        value
    }
}

/// The word `table` spells the octave-less pitch class of `pitch` with, or `None` if the
/// language has no spelling for it (a triple sharp, a quarter tone in a language without them).
///
/// Among several spellings of one pitch (`es` and `ees`, `cs` and `c-sharp`), the shortest wins
/// and a tie goes to the alphabetically first — a deterministic choice, so the same
/// transformation always writes the same text. A caller that already has a word spelling the
/// pitch should keep it rather than ask this function: see [`spells`].
#[must_use]
pub fn spelling_for(table: &PitchNameTable, pitch: Pitch) -> Option<&str> {
    table
        .0
        .iter()
        .filter(|(_, candidate)| same_class(**candidate, pitch))
        .map(|(word, _)| word.as_str())
        .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
}

/// Whether `word` spells `pitch`'s class under `table` — so an existing spelling (`ees`) can be
/// kept rather than replaced by [`spelling_for`]'s choice (`es`) when nothing about it changed.
#[must_use]
pub fn spells(table: &PitchNameTable, word: &str, pitch: Pitch) -> bool {
    table
        .get(word)
        .is_some_and(|candidate| same_class(*candidate, pitch))
}

/// Whether two pitches share a notename and alteration, whatever their octaves.
fn same_class(candidate: Pitch, pitch: Pitch) -> bool {
    candidate.notename == pitch.notename && candidate.alteration == pitch.alteration
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn p(octave: i32, notename: i32, alteration: Rational) -> Pitch {
        Pitch {
            octave,
            notename,
            alteration,
        }
    }

    fn nat(octave: i32, notename: i32) -> Pitch {
        p(octave, notename, Rational::from_integer(0))
    }

    fn sharp() -> Rational {
        Rational::new(1, 2)
    }

    fn flat() -> Rational {
        Rational::new(-1, 2)
    }

    /// `\transpose c es { c d e }` → `{ es f g }`, observed with `\displayLilyMusic`.
    #[test]
    fn transposing_up_a_minor_third_matches_lilypond() {
        let interval = Interval::between(nat(-1, 0), p(-1, 2, flat()));
        assert_eq!(transpose(nat(-1, 0), interval), p(-1, 2, flat()));
        assert_eq!(transpose(nat(-1, 1), interval), nat(-1, 3));
        assert_eq!(transpose(nat(-1, 2), interval), nat(-1, 4));
    }

    /// `\transpose c es, { cis' d }` → `{ e f, }`, observed with `\displayLilyMusic`.
    #[test]
    fn transposing_down_across_an_octave_matches_lilypond() {
        let interval = Interval::between(nat(-1, 0), p(-2, 2, flat()));
        assert_eq!(transpose(p(0, 0, sharp()), interval), nat(-1, 2));
        assert_eq!(transpose(nat(-1, 1), interval), nat(-2, 3));
    }

    #[test]
    fn interval_names_match_the_pitches_they_name() {
        let c = nat(-1, 0);
        let cases = [
            ("M3", nat(-1, 2)),
            ("m3", p(-1, 2, flat())),
            ("P5", nat(-1, 4)),
            ("A4", p(-1, 3, sharp())),
            ("d5", p(-1, 4, flat())),
            ("P8", nat(0, 0)),
            ("-m2", nat(-2, 6)),
            ("M9", nat(0, 1)),
        ];
        for (name, target) in cases {
            let interval = Interval::parse_name(name).unwrap();
            assert_eq!(interval, Interval::between(c, target), "{name}");
            assert_eq!(transpose(c, interval), target, "{name}");
        }
        for invalid in ["P3", "M5", "x3", "M0", "M16", "", "M"] {
            assert_eq!(Interval::parse_name(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn respelling_keeps_the_height_and_follows_the_policy() {
        let cis = p(-1, 0, sharp());
        let des = p(-1, 1, flat());
        assert_eq!(respell(des, SpellingPolicy::Sharps), cis);
        assert_eq!(respell(cis, SpellingPolicy::Flats), des);
        assert_eq!(respell(cis, SpellingPolicy::Simplest), cis);
        // `his` is `c` an octave up; `ces'` is `b`.
        assert_eq!(
            respell(p(-1, 6, sharp()), SpellingPolicy::Simplest),
            nat(0, 0)
        );
        assert_eq!(respell(p(0, 0, flat()), SpellingPolicy::Flats), nat(-1, 6));
        // A double sharp becomes the natural it sounds as.
        assert_eq!(
            respell(
                p(-1, 0, Rational::from_integer(1)),
                SpellingPolicy::Simplest
            ),
            nat(-1, 1)
        );
        // `fisis` sounds as `g`; `eisis` has no natural and keeps one accidental.
        assert_eq!(
            respell(p(-1, 3, Rational::from_integer(1)), SpellingPolicy::Flats),
            nat(-1, 4)
        );
        let eisis = p(-1, 2, Rational::from_integer(1));
        assert_eq!(respell(eisis, SpellingPolicy::Simplest), p(-1, 3, sharp()));
        for pitch in [cis, des, eisis, p(-1, 6, sharp())] {
            for policy in [
                SpellingPolicy::Sharps,
                SpellingPolicy::Flats,
                SpellingPolicy::Simplest,
            ] {
                assert_eq!(semitones(respell(pitch, policy)), semitones(pitch));
            }
        }
    }

    #[test]
    fn a_quarter_tone_is_left_alone() {
        let quarter = p(-1, 0, Rational::new(1, 4));
        assert_eq!(respell(quarter, SpellingPolicy::Sharps), quarter);
    }
}
