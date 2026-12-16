// SPDX-License-Identifier: MIT OR Apache-2.0

//! The generator for the `large` category.
//!
//! # Why these three are not committed
//!
//! `docs/CONVENTIONS.md` §8 forbids committing generated artefacts, and the three fixtures here
//! are together about a megabyte of `.ly` that says the same thing four thousand times. Committing
//! them would put that in every clone, in every diff that touches them, and in the repository's
//! history for ever, in exchange for saving forty milliseconds of generation on first use.
//!
//! So this module is the committed thing, and `fixtures/generated/` is git-ignored.
//!
//! # Deterministic, and why that matters
//!
//! There is no random number generator here. The pitch and duration sequences come from a
//! [linear congruential generator][lcg] with a fixed seed and fixed constants, so the same source
//! produces byte-identical files on every machine and every run.
//!
//! That is not tidiness. `groblens`'s central invariant is that an instrumented build produces
//! **byte-identical layout** to an uninstrumented one, and it checks that over this corpus. An
//! input that differed between the two runs would make the comparison meaningless. The workspace's
//! performance benchmarks run over the same files, and a benchmark whose input changes measures
//! nothing.
//!
//! [lcg]: https://en.wikipedia.org/wiki/Linear_congruential_generator

use std::fmt::Write as _;

use camino::Utf8Path;

use crate::corpus::Fixture;
use crate::error::{FixtureError, Result};

/// How many lines `large/long-file.ly` must exceed.
///
/// The minimum length the corpus commits to. Asserted by `tests/corpus.rs`, so a change to the
/// generator that quietly shortened it would be caught.
pub const LONG_FILE_MINIMUM_LINES: usize = 5_000;

/// The generator's seed.
///
/// Any fixed value would do. Changing it changes every generated fixture, which invalidates every
/// snapshot and every benchmark baseline taken over them — so it is a decision, not a knob.
const SEED: u64 = 0x111F_026E_2026_2024;

/// Write any generated fixture in `fixtures` that is not already on disk.
///
/// Called by [`Corpus::load`](crate::Corpus::load). Costs one `stat` per generated fixture on a
/// tree where they already exist, which is every run after the first.
///
/// **Blocks** on filesystem I/O (contract AC-5).
///
/// # Errors
///
/// [`FixtureError::Generate`] if a file cannot be written.
pub fn ensure_generated(root: &Utf8Path, fixtures: &[Fixture]) -> Result<()> {
    for fixture in fixtures {
        let meta = fixture.metadata();
        if !meta.generated || fixture.path().is_file() {
            continue;
        }

        let path = root.join(&meta.path);
        let Some(contents) = generate(&meta.id) else {
            // A manifest entry marked `generated` that this build has no generator for. Reported
            // rather than silently skipped, because the file will then be missing and
            // `Corpus::missing_files` will say so with the same identifier.
            tracing::warn!(id = %meta.id, "no generator for this fixture");
            continue;
        };

        write(&meta.id, &path, &contents)?;
        tracing::info!(id = %meta.id, path = %path, bytes = contents.len(), "generated fixture");
    }
    Ok(())
}

/// The contents of a generated fixture, by identifier.
///
/// Public so that the corpus test can regenerate and compare without going through the filesystem,
/// which is how determinism is actually asserted.
#[must_use]
pub fn generate(id: &str) -> Option<String> {
    match id {
        "large/multi-movement" => Some(multi_movement()),
        "large/dense-orchestral-page" => Some(dense_orchestral_page()),
        "large/long-file" => Some(long_file()),
        _ => None,
    }
}

fn write(id: &str, path: &Utf8Path, contents: &str) -> Result<()> {
    let failure = |source: std::io::Error| FixtureError::Generate {
        id: id.to_owned(),
        path: path.to_owned(),
        source,
    };

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(failure)?;
    }
    std::fs::write(path, contents).map_err(failure)
}

/// A deterministic sequence, so that "random-looking" music is the same everywhere.
struct Sequence(u64);

impl Sequence {
    const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Numerical Recipes' constants. The low bits of an LCG are poor; this takes from the top.
    fn next(&mut self, modulus: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        if modulus == 0 {
            return 0;
        }
        usize::try_from(self.0 >> 33).unwrap_or(0) % modulus
    }

    /// One element of `from`. The empty string if `from` is empty, which no call site does — the
    /// fallback is here so that the function has no panicking path rather than because it is
    /// reachable.
    fn pick(&mut self, from: &[&'static str]) -> &'static str {
        let index = self.next(from.len());
        from.get(index).copied().unwrap_or_default()
    }
}

const PITCHES: [&str; 7] = ["c", "d", "e", "f", "g", "a", "b"];
const OCTAVES: [&str; 3] = ["", "'", "''"];
const ARTICULATIONS: [&str; 5] = ["", "", "-.", "->", "--"];

/// Rhythms that fill exactly one bar, per time signature.
///
/// Durations are drawn from these rather than picked freely, and that is not decoration: every
/// generated bar ends with a **bar check**, and a bar check that does not hold is a warning. Free
/// durations produced a corpus in which the three largest fixtures all compiled with warnings for a
/// reason that had nothing to do with what they are for.
///
/// The corpus does exercise a failing bar check — deliberately, in `syntax/bar-checks`, which is
/// declared `compiles-with-warnings` and exists to. Doing it accidentally in three more places
/// would only make those three harder to read.
const RHYTHMS_4_4: [&str; 6] = [
    "4 4 4 4",
    "8 8 4 4 4",
    "2 4 4",
    "8 8 8 8 2",
    "4. 8 2",
    "16 16 16 16 4 2",
];
const RHYTHMS_3_4: [&str; 4] = ["4 4 4", "8 8 4 4", "2 4", "4. 8 4"];
const RHYTHMS_6_8: [&str; 4] = ["8 8 8 8 8 8", "4. 4.", "4 8 4 8", "8 8 8 4."];
const RHYTHMS_2_2: [&str; 4] = ["2 2", "4 4 2", "4 4 4 4", "1"];

/// The rhythms that fill one bar of `time`.
fn rhythms(time: &str) -> &'static [&'static str] {
    match time {
        "3/4" => &RHYTHMS_3_4,
        "6/8" => &RHYTHMS_6_8,
        "2/2" => &RHYTHMS_2_2,
        _ => &RHYTHMS_4_4,
    }
}

/// One bar of music in `time`, ending in a bar check that holds.
fn bar(sequence: &mut Sequence, time: &str) -> String {
    let rhythm = sequence.pick(rhythms(time));
    let mut bar = String::new();

    for duration in rhythm.split_whitespace() {
        bar.push_str(sequence.pick(&PITCHES));
        bar.push_str(sequence.pick(&OCTAVES));
        bar.push_str(duration);
        bar.push_str(sequence.pick(&ARTICULATIONS));
        bar.push(' ');
    }

    bar.push('|');
    bar
}

/// A four-movement work: several staves each, in one `\book`.
fn multi_movement() -> String {
    let mut sequence = Sequence::new(SEED);
    let mut out = String::from(
        "\\version \"2.24.0\"\n\
         % GENERATED by lilyfixtures::generate — do not edit, and do not commit.\n\
         % A four-movement work for string quartet. The `large` category's multi-movement case.\n\
         \\header { title = \"Quartet in Four Movements\" composer = \"lilyfixtures\" }\n\n",
    );

    let movements = [
        ("Allegro", "4/4", "c \\major", "4 = 132"),
        ("Adagio", "3/4", "a \\minor", "4 = 56"),
        ("Scherzo", "6/8", "f \\major", "4. = 108"),
        ("Finale", "2/2", "c \\major", "2 = 96"),
    ];

    out.push_str("\\book {\n");
    for (name, time, key, tempo) in movements {
        let _ = write!(
            out,
            "  \\bookpart {{\n    \\header {{ piece = \"{name}\" }}\n    \\score {{\n      \\new StaffGroup <<\n"
        );
        for (index, part) in ["Violin I", "Violin II", "Viola", "Violoncello"]
            .into_iter()
            .enumerate()
        {
            let clef = match index {
                2 => "alto",
                3 => "bass",
                _ => "treble",
            };
            let _ = write!(
                out,
                "        \\new Staff \\with {{ instrumentName = \"{part}\" }} {{\n          \\clef {clef} \\key {key} \\time {time} \\tempo {tempo}\n"
            );
            for _ in 0..24 {
                out.push_str("          ");
                out.push_str(&bar(&mut sequence, time));
                out.push('\n');
            }
            out.push_str("        }\n");
        }
        out.push_str("      >>\n    }\n  }\n");
    }
    out.push_str("}\n");
    out
}

/// One page as dense as an orchestral score gets: sixteen staves, small, closely spaced.
fn dense_orchestral_page() -> String {
    let mut sequence = Sequence::new(SEED ^ 0x5151_5151);
    let parts = [
        "Piccolo",
        "Flute",
        "Oboe",
        "Clarinet",
        "Bassoon",
        "Horn",
        "Trumpet",
        "Trombone",
        "Tuba",
        "Timpani",
        "Harp",
        "Violin I",
        "Violin II",
        "Viola",
        "Violoncello",
        "Contrabass",
    ];

    let mut out = String::from(
        "\\version \"2.24.0\"\n\
         % GENERATED by lilyfixtures::generate — do not edit, and do not commit.\n\
         % Sixteen staves of continuous semiquavers on one page: the densest thing the geometry\n\
         % engine of `groblens` and the collision analysis of `grobtrace` will be asked to index.\n\
         #(set-global-staff-size 12)\n\
         \\paper { top-margin = 5\\mm bottom-margin = 5\\mm ragged-bottom = ##f }\n\n\
         \\score {\n  \\new StaffGroup <<\n",
    );

    for (index, part) in parts.into_iter().enumerate() {
        let clef = match index {
            8 | 14 | 15 => "bass",
            13 => "alto",
            _ => "treble",
        };
        let _ = write!(
            out,
            "    \\new Staff \\with {{ instrumentName = \\markup \\tiny \"{part}\" }} {{\n      \\clef {clef} \\time 4/4\n"
        );
        for _ in 0..8 {
            out.push_str("      ");
            out.push_str(&bar(&mut sequence, "4/4"));
            out.push('\n');
        }
        out.push_str("    }\n");
    }

    out.push_str("  >>\n  \\layout { }\n}\n");
    out
}

/// A LilyPond identifier for phrase `index`.
///
/// **A LilyPond identifier cannot contain a digit.** `phrase0 = { c4 }` is a syntax error —
/// `syntax error, unexpected UNSIGNED, expecting '.' or '='` — which is not obvious, is not what a
/// Rust or C programmer expects, and is exactly the sort of thing a generated file gets wrong five
/// hundred times at once. So the index is spelled in letters: `phraseAaa`, `phraseAab`, and so on.
///
/// Found by `lilyforge fixtures verify`, which is what that command is for.
fn phrase_name(index: usize) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz";

    let mut letters = String::new();
    let mut remaining = index;
    // Three base-26 digits, most significant first, which addresses 17 576 phrases — an order of
    // magnitude more than the generator produces.
    for divisor in [26 * 26, 26, 1] {
        let digit = (remaining / divisor) % 26;
        remaining %= divisor;
        letters.push(char::from(ALPHABET.get(digit).copied().unwrap_or(b'a')));
    }

    format!("phrase{letters}")
}

/// A file of more than five thousand lines.
///
/// # Where the length comes from, and why it is not five thousand bars
///
/// This fixture exists for the **source text**: `lilyparse`'s incremental reparsing, `lilycore`'s
/// line index, and the performance benchmarks over both. What it needs is five thousand lines of
/// real LilyPond that a parser must walk.
///
/// LilyPond costs roughly **30 ms per bar engraved**, measured. So a first version of this generator
/// — one bar per line, 5 100 bars, all of them played — took LilyPond over a minute, which made
/// `lilyforge fixtures verify` take longer on this one fixture than on everything else in the corpus
/// put together, for a property no test was asserting.
///
/// The length therefore lives in **one note per line**, which is a real if verbose way to write
/// LilyPond and is the *harder* case for a line index anyway: many short lines rather than few long
/// ones. Five thousand lines is about five hundred phrases, of which the `\score` plays sixty — so
/// the parser sees the whole file and the engraver sees a page or two. Measured: **3.0 s**.
fn long_file() -> String {
    /// How many phrases to define. Ten lines each, so this sets the file's length.
    const PHRASES: usize = 520;
    /// How many of them the score actually plays.
    const PLAYED: usize = 60;

    let mut sequence = Sequence::new(SEED ^ 0x7777_7777);
    let mut out = String::from(
        "\\version \"2.24.0\"\n\
         % GENERATED by lilyfixtures::generate — do not edit, and do not commit.\n\
         % More than five thousand lines in one compilation unit: the fixture that says whether the\n\
         % incremental parser and the line index of `lilycore` scale.\n\
         %\n\
         % One note per line, and far more material defined than any one score plays — which is both\n\
         % what a real part-book looks like and what keeps a five-thousand-line fixture compiling in\n\
         % seconds. See `lilyfixtures::generate::long_file`.\n\n",
    );

    for index in 0..PHRASES {
        let name = phrase_name(index);
        let _ = writeln!(out, "% Phrase {index:04}");
        let _ = writeln!(out, "{name} =");
        out.push_str("  {\n");

        let rhythm = sequence.pick(rhythms("4/4"));
        for duration in rhythm.split_whitespace() {
            let _ = writeln!(
                out,
                "    {}{}{}{}",
                sequence.pick(&PITCHES),
                sequence.pick(&OCTAVES),
                duration,
                sequence.pick(&ARTICULATIONS)
            );
        }

        out.push_str("    |\n  }\n\n");
    }

    out.push_str("\\score {\n  {\n");
    for index in 0..PLAYED {
        // Spread across the whole preamble, so that a reader editing near the top and a reader
        // editing near the bottom both touch something the score depends on.
        let phrase = (index * PHRASES) / PLAYED;
        let _ = writeln!(out, "    \\{}", phrase_name(phrase));
    }
    out.push_str("  }\n  \\layout { }\n}\n");
    out
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn generation_is_deterministic() {
        for id in [
            "large/multi-movement",
            "large/dense-orchestral-page",
            "large/long-file",
        ] {
            let first = generate(id).expect("a generator exists");
            let second = generate(id).expect("a generator exists");
            assert_eq!(first, second, "{id} is not reproducible");
            assert!(!first.is_empty(), "{id} is empty");
        }
    }

    #[test]
    fn an_unknown_identifier_has_no_generator() {
        assert_eq!(generate("large/imaginary"), None);
    }

    #[test]
    fn the_long_file_clears_the_stated_floor() {
        let long = generate("large/long-file").unwrap();
        assert!(
            long.lines().count() > LONG_FILE_MINIMUM_LINES,
            "{} lines",
            long.lines().count()
        );
    }

    #[test]
    fn the_dense_page_has_a_staff_for_every_named_part() {
        let dense = generate("large/dense-orchestral-page").unwrap();
        // `\\new Staff \\with`, not `\\new Staff`: the latter also matches `\\new StaffGroup`.
        assert_eq!(dense.matches("\\new Staff \\with").count(), 16);
        assert!(dense.contains("Contrabass"));
    }

    #[test]
    fn the_multi_movement_work_has_four_bookparts_of_four_staves() {
        let work = generate("large/multi-movement").unwrap();
        assert_eq!(work.matches("\\bookpart").count(), 4);
        assert_eq!(work.matches("\\new Staff \\with").count(), 16);
    }

    #[test]
    fn every_generated_fixture_declares_a_version() {
        for id in [
            "large/multi-movement",
            "large/dense-orchestral-page",
            "large/long-file",
        ] {
            assert!(
                generate(id).unwrap().starts_with("\\version \""),
                "{id} has no \\version"
            );
        }
    }

    /// Every generated bar must fill its bar, because every generated bar ends with a bar check.
    #[test]
    fn every_rhythm_fills_exactly_one_bar() {
        /// A duration string as a fraction of a semibreve.
        fn value(duration: &str) -> f64 {
            let dots = duration.chars().filter(|c| *c == '.').count();
            let plain: String = duration.chars().filter(char::is_ascii_digit).collect();
            let base = 1.0 / plain.parse::<f64>().unwrap_or(1.0);
            // A dot adds half of what precedes it, so n dots multiply by 2 - 2^-n.
            base * (2.0 - 2.0_f64.powi(-(i32::try_from(dots).unwrap_or(0))))
        }

        for (time, expected) in [("4/4", 1.0), ("3/4", 0.75), ("6/8", 0.75), ("2/2", 1.0)] {
            for rhythm in rhythms(time) {
                let total: f64 = rhythm.split_whitespace().map(value).sum();
                assert!(
                    (total - expected).abs() < 1e-9,
                    "{time} rhythm `{rhythm}` sums to {total}, not {expected}"
                );
            }
        }
    }

    /// A LilyPond identifier is letters only, and every generated one must be distinct.
    #[test]
    fn phrase_names_are_alphabetic_and_unique() {
        let mut seen = std::collections::BTreeSet::new();
        for index in 0..2_000 {
            let name = phrase_name(index);
            assert!(
                name.chars().all(|c| c.is_ascii_alphabetic()),
                "`{name}` is not a LilyPond identifier"
            );
            assert!(seen.insert(name.clone()), "`{name}` was generated twice");
        }
    }

    /// The generated file must contain no identifier with a digit in it, which is the mistake this
    /// fixture made until `fixtures verify` caught it.
    #[test]
    fn the_long_file_declares_no_identifier_containing_a_digit() {
        let long = generate("large/long-file").unwrap();
        for line in long.lines() {
            if let Some(name) = line.strip_suffix(" =") {
                assert!(
                    name.chars().all(|c| c.is_ascii_alphabetic()),
                    "`{name}` is not a LilyPond identifier"
                );
            }
        }
    }

    #[test]
    fn the_sequence_stays_within_its_modulus() {
        let mut sequence = Sequence::new(1);
        for modulus in 1..20 {
            for _ in 0..50 {
                assert!(sequence.next(modulus) < modulus);
            }
        }
        // A modulus of zero would be a division by zero, which is a panic in disguise.
        assert_eq!(sequence.next(0), 0);
    }
}
