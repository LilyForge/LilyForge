// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reproduces `crate::music::relative`'s own module documentation: LilyPond's `\relative`
//! nearest-octave convention, against a real installed LilyPond, rather than trusting the crate's
//! own transcription of it. Gated by `require_lilypond`, following the same discipline as
//! `moment_oracle.rs`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fmt::Write as _;
use std::process::Command;

use lilyfixtures::require_lilypond;

/// Compiles a throwaway `.ly` file containing one `\displayLilyMusic` call per `(name, relative
/// body)` pair and returns each name's captured `\absolute { ... }` line.
///
/// Matched **positionally**, not by sentinel: `#(ly:message ...)` (the sentinel mechanism
/// `moment_oracle.rs` uses) runs at *parse* time, while `\displayLilyMusic`'s own output happens
/// later, during music interpretation — interleaving every sentinel before any display output
/// rather than around each one. `\displayLilyMusic` calls inside one sequential `{ }` block are
/// themselves interpreted in written order, so the *n*-th `\absolute { ... }` line in the output
/// corresponds to the *n*-th case, which is what this function relies on instead.
fn resolve_absolute(binary: &camino::Utf8Path, cases: &[(&str, &str)]) -> Vec<String> {
    let scratch = std::env::temp_dir().join("lilyforge-relative-pitch-oracle");
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let ly_file = scratch.join("probe.ly");

    let mut source = String::from("\\version \"2.26.0\"\n");
    for (name, body) in cases {
        let _ = writeln!(source, "mus{name} = \\relative c' {{ {body} }}");
    }
    source.push_str("{\n");
    for (name, _) in cases {
        let _ = writeln!(source, "  \\displayLilyMusic \\mus{name}");
    }
    source.push_str("}\n");
    std::fs::write(&ly_file, source).expect("writing the probe file");

    let output = lilyfixtures::run_lilypond(
        Command::new(binary.as_str())
            .arg("-dno-point-and-click")
            .arg("-o")
            .arg("out")
            .arg("probe.ly")
            .current_dir(&scratch)
            .env("LC_ALL", "C"),
    )
    .expect("running lilypond");
    let _ = std::fs::remove_dir_all(&scratch);

    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // `\displayLilyMusic` wraps long note lists onto a following line (`\absolute {\n  ...\n}`)
    // rather than always keeping everything on one line, so blocks are extracted by bracket
    // matching and their interior whitespace normalised, not read line-by-line.
    let mut blocks = Vec::new();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("\\absolute {") {
        let after_open = &rest[start + "\\absolute {".len()..];
        let end = after_open
            .find('}')
            .unwrap_or_else(|| panic!("unterminated \\absolute block in: {text}"));
        let interior = after_open[..end]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        blocks.push(format!("\\absolute {{ {interior} }}"));
        rest = &after_open[end + 1..];
    }
    assert_eq!(
        blocks.len(),
        cases.len(),
        "expected {} \\absolute blocks, one per case, got {} in: {text}",
        cases.len(),
        blocks.len()
    );
    blocks
}

#[test]
fn relative_octave_placement_matches_a_real_lilypond_for_every_interval_class() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();

    // One case per diatonic interval class up from `c'` (2nd through 7th), each `c` -> `<note>`,
    // reproducing the module doc's derivation that a diatonic-step distance of 3 (4th) beats 4
    // (5th) and so on, symmetric across the modulus.
    let cases: &[(&str, &str, &str)] = &[
        ("Second", "c d", "c'4 d'4"),
        ("Third", "c e", "c'4 e'4"),
        ("Fourth", "c f", "c'4 f'4"),
        ("Fifth", "c g", "c'4 g4"),
        ("Sixth", "c a", "c'4 a4"),
        ("Seventh", "c b", "c'4 b4"),
        // The augmented-4th / diminished-5th pair: equal chromatic (semitone) distance from `c'`,
        // opposite octave placement — the exact case a textbook chromatic nearest-pitch rule would
        // get wrong by having to tie-break arbitrarily, and LilyPond's diatonic rule does not.
        ("AugFourth", "c fis", "c'4 fis'4"),
        ("DimFifth", "c ges", "c'4 ges4"),
        // A chain of consecutive ascending fourths: each note resolved only against its immediate
        // predecessor, climbing one octave group at a time.
        (
            "FourthChain",
            "c f b e a d g c",
            "c'4 f'4 b'4 e''4 a''4 d'''4 g'''4 c''''4",
        ),
    ];

    let inputs: Vec<(&str, &str)> = cases.iter().map(|(n, b, _)| (*n, *b)).collect();
    let results = resolve_absolute(binary, &inputs);

    for ((name, _, expected_notes), absolute_block) in cases.iter().zip(results.iter()) {
        let expected = format!("\\absolute {{ {expected_notes} }}");
        assert_eq!(
            absolute_block, &expected,
            "case {name}: lilypond disagreed with the expected nearest-octave placement"
        );
    }
}
