// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reproduces the probes `docs/GLOSSARY.md`'s `moment` entry cites directly against a real,
//! installed LilyPond, rather than trusting a transcription of them. Gated by `require_lilypond`:
//! these are genuine oracle comparisons, not fixture-corpus checks the corpus's own provenance
//! already covers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::process::Command;

use lilyfixtures::require_lilypond;
use lilyparse::music::{Duration, Moment, Rational};

/// Compile a throwaway `.ly` file whose `#(begin ...)` block prints `marker` followed by
/// whatever Scheme values `body` displays, and return everything written to standard output
/// between two sentinels built from `marker` — the same discipline `lilytool::identify`'s own
/// probe uses (sentinels rather than positional parsing, so nothing about surrounding LilyPond
/// output can shift the result).
fn probe(binary: &camino::Utf8Path, marker: &str, body: &str) -> String {
    let scratch = std::env::temp_dir().join(format!("lilyforge-moment-oracle-{marker}"));
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    let ly_file = scratch.join("probe.ly");
    let begin = format!("LILYFORGE-{marker}-BEGIN");
    let end = format!("LILYFORGE-{marker}-END");
    std::fs::write(
        &ly_file,
        format!(
            "\\version \"2.26.0\"\n#(begin (display \"{begin}\") (newline) {body} (display \"{end}\") (newline))\n{{ c4 }}\n"
        ),
    )
    .expect("writing the probe file");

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

    let text = String::from_utf8_lossy(&output.stdout);
    let after_begin = text.split_once(&begin).expect("the begin sentinel").1;
    after_begin
        .split_once(&end)
        .expect("the end sentinel")
        .0
        .trim()
        .to_owned()
}

#[test]
fn moment_comparison_is_lexicographic_on_main_first_against_a_real_lilypond() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();

    // m3 = (main 1/4, grace -1/2), m4 = (main 1/8, grace 0). "Real total time" would sort m3
    // (-1/4) before m4 (1/8); lexicographic-by-main disagrees, and this is the probe's whole
    // point: which one the real engine actually implements.
    let result = probe(
        binary,
        "MOMENT-CMP",
        "(let ((m3 (ly:make-moment 1 4 -1 2)) (m4 (ly:make-moment 1 8 0 1)))
           (display (ly:moment<? m3 m4)) (newline)
           (display (ly:moment<? m4 m3)) (newline))",
    );
    let mut lines = result.lines();
    assert_eq!(lines.next(), Some("#f"), "m3<m4 must be #f: {result}");
    assert_eq!(lines.next(), Some("#t"), "m4<m3 must be #t: {result}");

    // Our own `Moment`'s derived `Ord` must agree with the real engine on this exact pair.
    let m3 = Moment {
        main: Rational::new(1, 4),
        grace: Rational::new(-1, 2),
    };
    let m4 = Moment {
        main: Rational::new(1, 8),
        grace: Rational::new(0, 1),
    };
    assert!(m4 < m3);
    assert!(m3 >= m4);
}

#[test]
fn grace_is_negative_in_a_real_grace_note_context() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();

    // `\applyContext` runs arbitrary Scheme with the running context handed to it, which is how
    // `measurePosition` is read from *inside* an actual `\grace` block rather than guessed at from
    // the outside — the same technique this module's own analysis probe used.
    let scratch = std::env::temp_dir().join("lilyforge-moment-oracle-GRACE-SIGN");
    std::fs::create_dir_all(&scratch).expect("scratch directory");
    std::fs::write(
        scratch.join("probe.ly"),
        "\\version \"2.26.0\"\n\
         before = \\applyContext #(lambda (ctx)\n\
         \x20 (let ((mp (ly:context-property ctx 'measurePosition)))\n\
         \x20   (format (current-error-port) \"LILYFORGE-GRACE-BEFORE main=~a grace=~a\\n\"\n\
         \x20           (ly:moment-main mp) (ly:moment-grace mp))))\n\
         after = \\applyContext #(lambda (ctx)\n\
         \x20 (let ((mp (ly:context-property ctx 'measurePosition)))\n\
         \x20   (format (current-error-port) \"LILYFORGE-GRACE-AFTER main=~a grace=~a\\n\"\n\
         \x20           (ly:moment-main mp) (ly:moment-grace mp))))\n\
         { \\new Voice { \\grace { \\before d16 } \\after c4 } }\n",
    )
    .expect("writing the probe file");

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

    let stderr = String::from_utf8_lossy(&output.stderr);
    let before = stderr
        .lines()
        .find(|line| line.contains("LILYFORGE-GRACE-BEFORE"))
        .unwrap_or_else(|| panic!("no BEFORE line in stderr:\n{stderr}"));
    let after = stderr
        .lines()
        .find(|line| line.contains("LILYFORGE-GRACE-AFTER"))
        .unwrap_or_else(|| panic!("no AFTER line in stderr:\n{stderr}"));

    assert!(
        before.contains("grace=-1/16"),
        "grace note position must be negative: {before}"
    );
    assert!(
        after.contains("grace=0"),
        "the main note's position must have grace 0: {after}"
    );
}

#[test]
fn duration_length_matches_the_real_engines_formula() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();

    let cases: &[(i8, u8)] = &[(2, 0), (3, 1), (0, 0), (-1, 0), (-2, 0), (2, 2), (1, 1)];
    for &(log, dots) in cases {
        let result = probe(
            binary,
            &format!("DUR-{log}-{dots}"),
            &format!("(display (ly:duration->number (ly:make-duration {log} {dots}))) (newline)"),
        );
        let expected = Duration::new(log).with_dots(dots).length();
        let actual: Rational = parse_rational(&result);
        assert_eq!(
            actual, expected,
            "log={log} dots={dots}: real={result}, ours={expected}"
        );
    }
}

fn parse_rational(text: &str) -> Rational {
    if let Some((n, d)) = text.split_once('/') {
        Rational::new(
            n.parse().expect("numerator"),
            d.parse().expect("denominator"),
        )
    } else {
        Rational::from_integer(text.parse().expect("integer"))
    }
}
