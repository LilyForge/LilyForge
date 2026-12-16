// SPDX-License-Identifier: MIT OR Apache-2.0

//! `lilyparse::transform` against a real LilyPond: what LilyPond reads after a transformation is
//! what it read before — or, for a transposition, what `\transpose` itself makes of the original.
//!
//! Each case's source and its transformed source are compiled with the music printed by
//! `display-lily-music` (absolute pitches, every duration written, variables expanded), and the
//! two printouts must be identical. This is independent of `lilyparse`'s own analysis, which the
//! transformation's built-in verification uses: here the judge is LilyPond. Gated by
//! `require_lilypond`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::process::Command;

use lilycore::span::{TextRange, TextSize};
use lilyfixtures::require_lilypond;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::transform::{
    plan, Operation, TransformDocument, TransformInput, TupletForm, Verification,
};

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).unwrap()
}

fn marked(source: &str) -> (String, TextRange) {
    if let Some(cursor) = source.find('‸') {
        return (
            source.replacen('‸', "", 1),
            TextRange::empty(TextSize::from(u32::try_from(cursor).unwrap())),
        );
    }
    let start = source.find('«').unwrap();
    let without = source.replacen('«', "", 1);
    let end = without.find('»').unwrap();
    (
        without.replacen('»', "", 1),
        TextRange::new(
            TextSize::from(u32::try_from(start).unwrap()),
            TextSize::from(u32::try_from(end).unwrap()),
        )
        .unwrap(),
    )
}

fn transformed(source: &str, operation: &Operation) -> (String, String) {
    let (text, selection) = marked(source);
    let documents = [TransformDocument {
        key: "probe.ly".to_owned(),
        text: text.clone(),
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    let resolve = |_: &str, _: &str| None;
    let planned = plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document: 0,
            selection,
            db: db(),
            resolve_include: &resolve,
        },
        operation,
    )
    .unwrap_or_else(|refusal| panic!("{operation:?} refused: {refusal:?}"));
    assert!(
        matches!(planned.verification, Verification::Verified { .. }),
        "{operation:?}: {:#?}",
        planned.verification
    );
    (text, planned.changes[0].new_text.clone())
}

/// LilyPond's printout of `\music` in `source`.
fn display(binary: &camino::Utf8Path, source: &str, name: &str) -> String {
    display_with(binary, source, &[], name)
}

/// LilyPond's printout of `\music` in `source`, compiled beside `files` it may include.
fn display_with(
    binary: &camino::Utf8Path,
    source: &str,
    files: &[(&str, &str)],
    name: &str,
) -> String {
    let scratch = std::env::temp_dir().join(format!(
        "lilyforge-transform-oracle-{}-{name}",
        std::process::id()
    ));
    std::fs::create_dir_all(&scratch).unwrap();
    for (path, text) in files {
        let target = scratch.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, text).unwrap();
    }
    let file = format!(
        "\\version \"2.26.0\"\n{source}\n\\language \"nederlands\"\n#(begin (display \"@@\") (display-lily-music music) (display \"@@\"))\n"
    );
    std::fs::write(scratch.join("probe.ly"), file).unwrap();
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
    let parts: Vec<&str> = text.split("@@").collect();
    assert_eq!(
        parts.len(),
        3,
        "unexpected LilyPond output for {name}:\n{text}"
    );
    assert!(
        !text.contains("error:"),
        "LilyPond reported an error for {name}:\n{text}"
    );
    // `\absolute` is how LilyPond prints the boundary of music `\relative` already read, and a
    // pair of braces is how it prints a variable's own sequence: grouping in the printout, not a
    // difference in pitch, duration or order.
    parts[1]
        .split_whitespace()
        .filter(|word| !matches!(*word, "\\absolute" | "{" | "}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
#[allow(clippy::too_many_lines)] // One case per transformation, each a few lines.
fn lilypond_reads_the_transformed_source_as_the_transformation_claims() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();
    let preserving: &[(&str, &str, Operation)] = &[
        (
            "to-absolute",
            "music = \\relative c' { c4 ‸e g c b, <c e g>2 q4 f }",
            Operation::ToAbsolute,
        ),
        (
            "to-relative",
            "music = { c'4 ‸e' g' c'' b <c' e' g'>2 a, }",
            Operation::ToRelative { reference: None },
        ),
        (
            "language",
            "\\language \"italiano\"\nmusic = \\relative do' { do4 ‸re mib fad sol2 }",
            Operation::ChangeLanguage {
                language: "english".to_owned(),
            },
        ),
        (
            "explicit",
            "music = { c4 «d e8 f g2 a» }",
            Operation::MakeDurationsExplicit,
        ),
        (
            "redundant",
            "music = { «c4 d4 e8 f8 g8» }",
            Operation::RemoveRedundantDurations,
        ),
        (
            "extract",
            "music = \\relative c' { c2 «d e4» f }",
            Operation::ExtractVariable {
                name: "motif".to_owned(),
            },
        ),
        (
            "inline",
            "motif = { d e }\nmusic = \\relative c' { c4 \\mo‸tif f }",
            Operation::InlineVariable {
                remove_definition: true,
            },
        ),
    ];
    for (name, source, operation) in preserving {
        let (before, after) = transformed(source, operation);
        assert_eq!(
            display(binary, &before, name),
            display(binary, &after, name),
            "{name}: LilyPond read the result differently\n{after}"
        );
    }

    // A transposition must read as `\transpose` applied to the original.
    // `\transpose` inside `\relative` is read before the relative conversion, so the expectation is
    // written in absolute pitches, after checking that is what the original means.
    let (before, after) = transformed(
        "music = \\relative c' { «c4 d e» f g }",
        &Operation::TransposeInterval {
            interval: "M3".to_owned(),
        },
    );
    assert_eq!(
        display(binary, &before, "transpose-before"),
        display(binary, "music = { c'4 d' e' f' g' }", "transpose-absolute")
    );
    assert_eq!(
        display(binary, &after, "transpose-after"),
        display(
            binary,
            "music = { \\transpose c e { c'4 d' e' } f' g' }",
            "transpose-expected"
        )
    );

    // A tag marks the music and leaves it as it was.
    let (before, after) = transformed(
        "music = { c4 «d e» f }",
        &Operation::Wrap(lilyparse::transform::Scaffold::Tag {
            name: "part".to_owned(),
        }),
    );
    assert_eq!(display(binary, &before, "tag-before"), "c4 d4 e4 f4");
    assert_eq!(
        display(binary, &after, "tag-after"),
        "c4 \\tag #'part d4 e4 f4"
    );

    // A respelling changes spelling and nothing else: every note lands on the same key.
    let (before, after) = transformed(
        "music = \\relative c' { «cis4 dis eis bis» c }",
        &Operation::Respell {
            policy: lilyparse::music::transpose::SpellingPolicy::Flats,
        },
    );
    assert_eq!(
        display(binary, &before, "respell-before"),
        "cis'4 dis'4 eis'4 bis4 c'4"
    );
    assert_eq!(
        display(binary, &after, "respell-after"),
        "des'4 ees'4 f'4 c'4 c'4"
    );

    // A tuplet wrap must read as the same notes, scaled by the tuplet.
    let (_, after) = transformed(
        "music = { «c8 d e» f }",
        &Operation::WrapTuplet {
            ratio: "3/2".to_owned(),
            form: TupletForm::Tuplet,
        },
    );
    assert_eq!(
        display(binary, &after, "tuplet"),
        display(
            binary,
            "music = { \\tuplet 3/2 { c8 d8 e8 } f8 }",
            "tuplet-expected"
        )
    );
}

/// The rhythm transformations and `move-definition`, each judged by LilyPond: a scaling, a split or
/// a join must print as the rhythm it claims — written out by hand in absolute pitches and explicit
/// durations, and printed by LilyPond too — and a moved definition must print exactly as it did in
/// place, read through the include the transformation wrote.
#[test]
#[allow(clippy::too_many_lines)] // One case per claim, each a few lines, as above.
fn lilypond_reads_rhythm_rewrites_and_moved_definitions_as_claimed() {
    let Some(toolchain) = require_lilypond() else {
        return;
    };
    let binary = toolchain.binary().as_utf8_path();
    let claims: &[(&str, &str, Operation, &str)] = &[
        (
            // A later note inherits the duration the scaled one had: it must not change with it.
            "scale-double",
            "music = { «c4 d» e f }",
            Operation::ScaleDurations {
                factor: "2".to_owned(),
            },
            "music = { c2 d2 e4 f4 }",
        ),
        (
            "scale-half-relative-dotted",
            "music = \\relative c' { «c4. d8» e }",
            Operation::ScaleDurations {
                factor: "1/2".to_owned(),
            },
            "music = { c'8. d'16 e'8 }",
        ),
        (
            "scale-chord-and-rest",
            "music = \\relative c' { «<c e>4 r8 g'» a }",
            Operation::ScaleDurations {
                factor: "3/2".to_owned(),
            },
            "music = { <c' e'>4. r8. g'8. a'8 }",
        ),
        (
            "split-relative",
            "music = \\relative c' { «c'4.» d }",
            Operation::SplitDottedNotes,
            "music = { c''4~ c''8 d''4. }",
        ),
        (
            "split-double-dotted",
            "music = { «e'2..» f'8 }",
            Operation::SplitDottedNotes,
            "music = { e'2~ e'4~ e'8 f'8 }",
        ),
        (
            "join",
            "music = { «c'4~ c'8» d'8 }",
            Operation::JoinTiedNotes,
            "music = { c'4. d'8 }",
        ),
        (
            "join-relative-chain",
            "music = \\relative c'' { «g2~ g4~ g8» a }",
            Operation::JoinTiedNotes,
            "music = { g'2.. a'8 }",
        ),
    ];
    for (name, source, operation, claim) in claims {
        let (_, after) = transformed(source, operation);
        assert_eq!(
            display(binary, &after, name),
            display(binary, claim, &format!("{name}-claim")),
            "{name}: LilyPond read the result as something else\n{after}"
        );
    }

    // `move-definition`: the entry and a created include, compiled together.
    let (text, selection) =
        marked("vio‸lin = \\relative c' { c4 d e f | g2 g }\nmusic = { \\violin }");
    let documents = [TransformDocument {
        key: "probe.ly".to_owned(),
        text: text.clone(),
        project_owned: true,
        includes: BTreeMap::new(),
        absent_includes: Vec::new(),
    }];
    let resolve = |_: &str, path: &str| Some(path.to_owned());
    let planned = plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document: 0,
            selection,
            db: db(),
            resolve_include: &resolve,
        },
        &Operation::MoveDefinition {
            include: "parts/violin.ily".to_owned(),
        },
    )
    .unwrap_or_else(|refusal| panic!("move-definition refused: {refusal:?}"));
    assert!(
        matches!(planned.verification, Verification::Verified { .. }),
        "{:#?}",
        planned.verification
    );
    let entry = &planned.changes[0];
    let include = &planned.changes[1];
    assert_eq!(
        (entry.key.as_str(), include.key.as_str()),
        ("probe.ly", "parts/violin.ily")
    );
    assert!(include.document.is_none(), "the include is created");
    assert_eq!(
        display(binary, &text, "move-before"),
        display_with(
            binary,
            &entry.new_text,
            &[("parts/violin.ily", include.new_text.as_str())],
            "move-after"
        ),
        "move-definition: LilyPond read the moved definition differently\n{}\n{}",
        entry.new_text,
        include.new_text
    );
}
