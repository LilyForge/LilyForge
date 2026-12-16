// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyparse::music::analysis` against a real LilyPond.
//!
//! For each case, LilyPond itself prints the music with `display-lily-music` — absolute pitches,
//! every duration written, transpositions applied — and this test analyses both the original
//! source and LilyPond's rendering of it, then asserts the two analyses agree on every event's
//! pitches, length and moment. The analysis is therefore checked against what LilyPond read, not
//! against this crate's own transcription of the rules. Gated by `require_lilypond`, like the
//! other oracles in this directory.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::process::Command;

use lilycore::text::Text;
use lilyfixtures::require_lilypond;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::music::analysis::{analyze, AnalysisInput, EventKind, MusicAnalysis, UnitDocument};
use lilyparse::music::transpose::spelling_for;
use lilyparse::music::Pitch;

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap()
}

fn analyse(source: &str) -> MusicAnalysis {
    let text = Text::from_str(source).unwrap();
    let parse = lilyparse::parse_with_builtins(&text, Some(db()));
    let documents = [UnitDocument {
        root: parse.syntax(),
        includes: BTreeMap::new(),
    }];
    analyze(AnalysisInput {
        documents: &documents,
        entry: 0,
        db: db(),
    })
}

fn pitch(pitch: Option<Pitch>) -> String {
    pitch.map_or_else(
        || "?".to_owned(),
        |pitch| {
            let table = db().pitch_names("nederlands").unwrap();
            format!(
                "{}{:+}",
                spelling_for(table, pitch).unwrap_or("?"),
                pitch.octave
            )
        },
    )
}

/// One root's events, rendered with every fact the analysis claims.
fn events(analysis: &MusicAnalysis, index: usize) -> String {
    let Some(root) = analysis.roots.get(index) else {
        return String::new();
    };
    let mut out = String::new();
    for event in &root.events {
        let what = match &event.kind {
            EventKind::Note { pitch: p } => pitch(*p),
            EventKind::Chord { pitches, .. } => {
                format!(
                    "<{}>",
                    pitches
                        .iter()
                        .map(|p| pitch(*p))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            }
            EventKind::Rest { .. } => "r".to_owned(),
            EventKind::MultiMeasureRest => "R".to_owned(),
            EventKind::Skip => "s".to_owned(),
        };
        let start = event.start.map_or_else(
            || "?".to_owned(),
            |start| format!("{}{:+}", start.main, start.grace),
        );
        let length = event
            .length
            .map_or_else(|| "?".to_owned(), |length| length.to_string());
        let _ = write!(
            out,
            "{what}:{length}@{start}{} ",
            if event.tied { "~" } else { "" }
        );
    }
    out
}

/// Every case as one definition, in order — the text both LilyPond and the analysis read, so a
/// duration one case leaves out is inherited from the case before it for both alike.
fn definitions(cases: &[(&str, &str)]) -> String {
    let mut source = String::from("\\version \"2.26.0\"\n");
    for (index, (_, music)) in cases.iter().enumerate() {
        let _ = writeln!(source, "case{} = {music}", letters(index));
    }
    source
}

/// LilyPond's own rendering of each case's music.
fn display(binary: &camino::Utf8Path, cases: &[(&str, &str)]) -> Vec<String> {
    let scratch = std::env::temp_dir().join(format!(
        "lilyforge-music-analysis-oracle-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&scratch).unwrap();
    let mut source = definitions(cases);
    source.push_str("#(begin\n");
    for index in 0..cases.len() {
        let _ = writeln!(
            source,
            "  (display \"\\n@@CASE@@\\n\") (display-lily-music case{})",
            letters(index)
        );
    }
    source.push_str("  (display \"\\n@@CASE@@\\n\"))\n");
    std::fs::write(scratch.join("probe.ly"), source).unwrap();
    let output = lilyfixtures::run_lilypond(
        Command::new(binary.as_str())
            .args([
                "-dno-point-and-click",
                "-dno-print-pages",
                "-o",
                "out",
                "probe.ly",
            ])
            .current_dir(&scratch)
            .env("LC_ALL", "C"),
    )
    .expect("running lilypond");
    let _ = std::fs::remove_dir_all(&scratch);
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let parts: Vec<String> = text.split("@@CASE@@").map(str::to_owned).collect();
    assert_eq!(
        parts.len(),
        cases.len() + 2,
        "unexpected LilyPond output: {text}"
    );
    parts[1..=cases.len()].to_vec()
}

/// A variable-name suffix LilyPond accepts: letters only.
fn letters(mut index: usize) -> String {
    let mut out = String::new();
    loop {
        out.insert(0, char::from(b'a' + u8::try_from(index % 26).unwrap()));
        index /= 26;
        if index == 0 {
            return out;
        }
    }
}

#[test]
fn the_analysis_reads_music_the_way_lilypond_does() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let cases: &[(&str, &str)] = &[
        ("relative default", "\\relative { c' e g c b, a' }"),
        (
            "relative chords and q",
            "\\relative c' { <c e g>4 c <e g c'> q e <c g' e'>2 f }",
        ),
        (
            "simultaneous chain",
            "\\relative c' { c << g' e' >> a << { e' } \\\\ { a' } >> e }",
        ),
        (
            "insulated",
            "\\relative c' { c \\relative c'' { e } c \\fixed c'' { d } e \\absolute { g } c }",
        ),
        ("fixed", "\\fixed e' { c d e, f'' }"),
        (
            "transpose",
            "\\transpose c es, { cis'4 d \\key f \\major f }",
        ),
        (
            "transpose relative",
            "\\transpose c d \\relative c' { c e g c }",
        ),
        ("durations", "{ c4. d8 e16*2/3 f g2.. a\\breve b }"),
        (
            "tuplets",
            "\\relative c'' { c8 \\tuplet 3/2 { d e f } \\times 4/5 { g16 a b c d } e4 }",
        ),
        ("tuplet span", "{ c8 \\tuplet 3/2 4 { d16 e f g a b } c }"),
        (
            "grace",
            "\\relative c' { c4 \\grace { d16 e } f4 \\acciaccatura g8 a4 \\appoggiatura b8 c4 }",
        ),
        (
            "repeats",
            "\\relative c' { c2 \\repeat volta 2 { d e } \\alternative { { f } { g } } a }",
        ),
        ("unfold", "{ c4 \\repeat unfold 2 { d8 e } f }"),
        ("rests", "\\relative c' { c4 r8 s8 R1*2 d4\\rest e }"),
        (
            "ties and articulation",
            "\\relative c' { c2~ c8-. d-> e-- f\\p }",
        ),
        (
            "voices",
            "\\relative c'' { << { c4 d } \\\\ { e, f } >> g }",
        ),
    ];
    let displayed = display(toolchain.binary().as_utf8_path(), cases);
    let ours = analyse(&definitions(cases));
    assert!(
        ours.opaque.is_empty(),
        "the cases were not fully modelled: {:?}",
        ours.opaque
    );
    assert_eq!(ours.roots.len(), cases.len());
    for (index, ((name, _), rendering)) in cases.iter().zip(displayed).enumerate() {
        // Every duration is written in LilyPond's rendering, so it reads the same on its own.
        let theirs = analyse(&format!("\\version \"2.26.0\"\nx = {}\n", rendering.trim()));
        assert!(
            theirs.opaque.is_empty(),
            "case {name}: LilyPond's rendering was not fully modelled: {rendering}\n{:?}",
            theirs.opaque
        );
        assert!(!events(&ours, index).is_empty(), "case {name}: no events");
        assert_eq!(
            events(&ours, index),
            events(&theirs, 0),
            "case {name}: LilyPond read\n{rendering}"
        );
    }
}
