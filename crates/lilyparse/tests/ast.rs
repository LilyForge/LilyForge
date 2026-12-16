// SPDX-License-Identifier: MIT OR Apache-2.0

//! For a representative fixture from every corpus category, walk the typed AST and assert every
//! expected accessor returns the expected value; assert every accessor returns `None` gracefully
//! (never panics) on a deliberately malformed/recovered subtree from the parser's error-recovery
//! fixtures.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::{Corpus, FixtureFilter};
use lilyparse::ast::{AstNode, ChordModeChord, DrumModeMusic, LyricMusic, NoteKind, SourceFile};
use lilyparse::parser::parse;

fn ast_of(source: &str) -> SourceFile {
    let text = Text::from_str(source).expect("valid text");
    let parsed = parse(&text);
    SourceFile::cast(parsed.syntax()).expect("the root always casts")
}

#[test]
fn version_and_include_directives_round_trip() {
    let file = ast_of("\\version \"2.24.0\"\n\\include \"parts/violin.ily\"\n{ c4 }");
    let version = file.version().expect("a version directive");
    assert_eq!(
        version.version().expect("a version string").value(),
        "2.24.0"
    );

    let includes: Vec<_> = file.includes().collect();
    assert_eq!(includes.len(), 1);
    assert_eq!(
        includes[0].path().expect("an include path").value(),
        "parts/violin.ily"
    );
}

#[test]
fn include_path_unescapes_like_line_scanner() {
    let file = ast_of("\\include \"a\\\"b.ly\"\n");
    let includes: Vec<_> = file.includes().collect();
    assert_eq!(includes[0].path().expect("a path").value(), "a\"b.ly");
}

#[test]
fn assignment_name_and_value_are_reachable() {
    let file = ast_of("melody = { c4 d4 e4 f4 }\n");
    let assignment = file.assignments().next().expect("one assignment");
    assert_eq!(assignment.name().expect("a name").text(), "melody");
    assert!(assignment.value().is_some());
}

#[test]
fn note_pitch_octave_and_duration_are_reachable() {
    let file = ast_of("{ cis''4.. }\n");
    let score_body = file.top_level().next().expect("one top-level sequence");
    let note = lilyparse::ast::SequentialMusic::cast(score_body)
        .expect("a sequential music node")
        .items()
        .next()
        .and_then(lilyparse::ast::Note::cast)
        .expect("one note");
    assert_eq!(note.pitch().expect("a pitch token").text(), "cis");
    assert_eq!(note.octave_marks().count(), 2);
    let duration = note.duration().expect("a duration");
    assert_eq!(duration.length().expect("a length").text(), "4");
    assert_eq!(duration.augmentation_dots(), 2);
    assert_eq!(note.classify(), NoteKind::Pitch);
}

#[test]
fn duration_without_a_multiplier_reports_no_multiplier_tokens() {
    // Regression: the base length (`4`) is itself lexed as `SyntaxKind::Unsigned`, the same kind
    // a multiplier's numerator/denominator use — an earlier implementation of
    // `Duration::multiplier_tokens` filtered by kind alone and returned the base length as its
    // own "multiplier numerator" for a duration with no multiplier at all.
    let file = ast_of("{ c4 }\n");
    let note = lilyparse::ast::SequentialMusic::cast(file.top_level().next().expect("a sequence"))
        .expect("sequential music")
        .items()
        .next()
        .and_then(lilyparse::ast::Note::cast)
        .expect("one note");
    let duration = note.duration().expect("a duration");
    assert_eq!(duration.length().expect("a length").text(), "4");
    assert!(duration.multiplier_numerator().is_none());
    assert!(duration.multiplier_denominator().is_none());
}

#[test]
fn duration_multiplier_numerator_and_denominator_are_not_off_by_one() {
    // Regression: the same kind-only filter also shifted a real multiplier's fields by one —
    // `d4*3/2`'s tokens `[4, 3, 2]` reported `numerator = 4, denominator = 3` instead of `3, 2`.
    let file = ast_of("{ d4*3/2 }\n");
    let note = lilyparse::ast::SequentialMusic::cast(file.top_level().next().expect("a sequence"))
        .expect("sequential music")
        .items()
        .next()
        .and_then(lilyparse::ast::Note::cast)
        .expect("one note");
    let duration = note.duration().expect("a duration");
    assert_eq!(duration.length().expect("a length").text(), "4");
    assert_eq!(
        duration.multiplier_numerator().expect("a numerator").text(),
        "3"
    );
    assert_eq!(
        duration
            .multiplier_denominator()
            .expect("a denominator")
            .text(),
        "2"
    );
}

#[test]
fn rest_and_skip_classify_syntactically() {
    let file = ast_of("{ r4 R1 s2 S2 c4 }\n");
    let sequence = lilyparse::ast::SequentialMusic::cast(
        file.top_level().next().expect("one top-level sequence"),
    )
    .expect("sequential music");
    let kinds: Vec<_> = sequence
        .items()
        .filter_map(lilyparse::ast::Note::cast)
        .map(|note| note.classify())
        .collect();
    assert_eq!(
        kinds,
        vec![
            NoteKind::Rest,
            NoteKind::Rest,
            NoteKind::Skip,
            NoteKind::Skip,
            NoteKind::Pitch,
        ]
    );
}

#[test]
fn chord_pitches_are_reachable() {
    let file = ast_of("{ <c e g>4 }\n");
    let sequence = lilyparse::ast::SequentialMusic::cast(
        file.top_level().next().expect("one top-level sequence"),
    )
    .expect("sequential music");
    let chord = sequence
        .items()
        .find_map(lilyparse::ast::Chord::cast)
        .expect("one chord");
    let pitches: Vec<_> = chord
        .pitches()
        .map(|pitch| pitch.pitch().expect("a pitch token").text().to_owned())
        .collect();
    assert_eq!(pitches, vec!["c", "e", "g"]);
    assert!(chord.duration().is_some());
}

#[test]
fn spanners_are_reported_individually_never_paired() {
    let file = ast_of("{ c4( d4 e4) f4~ g4 }\n");
    let sequence = lilyparse::ast::SequentialMusic::cast(
        file.top_level().next().expect("one top-level sequence"),
    )
    .expect("sequential music");
    let spanners: Vec<_> = sequence.spanners().map(|s| s.kind()).collect();
    assert_eq!(
        spanners,
        vec![
            lilyparse::ast::SpannerKind::Slur,
            lilyparse::ast::SpannerKind::Slur,
            lilyparse::ast::SpannerKind::Tie,
        ]
    );
}

#[test]
fn drum_mode_note_is_distinguished_from_ordinary_note() {
    let file = ast_of("{ \\drummode { bd4 sn4 } c4 }\n");
    let sequence = lilyparse::ast::SequentialMusic::cast(
        file.top_level().next().expect("one top-level sequence"),
    )
    .expect("sequential music");
    let drum_music = sequence
        .items()
        .find_map(DrumModeMusic::cast)
        .expect("a \\drummode block");
    let names: Vec<_> = drum_music
        .notes()
        .map(|note| note.name().expect("a name").text().to_owned())
        .collect();
    assert_eq!(names, vec!["bd", "sn"]);

    // The ordinary note outside `\drummode` casts as `Note` but not as `DrumModeNote`.
    let ordinary_note = sequence
        .items()
        .filter_map(lilyparse::ast::Note::cast)
        .find(|note| note.pitch().map(|p| p.text().to_owned()) == Some("c".to_owned()))
        .expect("the ordinary note outside \\drummode");
    assert!(lilyparse::ast::DrumModeNote::cast(ordinary_note.syntax().clone()).is_none());
}

#[test]
fn chord_mode_and_figure_mode_are_reachable() {
    let file = ast_of("\\chordmode { c1:m7 d2/fis } \\figuremode { <6 4> <_> }\n");
    let chords: Vec<_> = file
        .syntax()
        .descendants()
        .filter_map(ChordModeChord::cast)
        .collect();
    assert_eq!(chords.len(), 2);
    assert_eq!(chords[0].root().expect("a root").text(), "c");
    assert_eq!(
        chords[0]
            .modifiers()
            .map(|t| t.text().to_owned())
            .collect::<Vec<_>>(),
        vec!["m", "7"]
    );
    assert!(chords[1].bass().is_some());

    let groups: Vec<_> = file
        .syntax()
        .descendants()
        .filter_map(lilyparse::ast::FigureModeGroup::cast)
        .collect();
    assert_eq!(groups.len(), 2);
}

/// Every accessor on every fixture in the corpus, including `errors/`, must never panic — this is
/// the AST's non-panicking contract, exercised broadly rather than fixture-by-fixture.
#[test]
fn ast_accessors_never_panic_over_the_whole_corpus() {
    let corpus = Corpus::load().expect("corpus loads");
    for fixture in corpus.select(&FixtureFilter::new()) {
        let text = Text::from_str(&fixture.text().unwrap_or_default())
            .unwrap_or_else(|_| Text::from_str("").expect("empty text is always valid"));
        let parsed = parse(&text);
        let file = SourceFile::cast(parsed.syntax()).expect("the root always casts");
        walk_and_touch_every_accessor(&file);
    }
}

fn walk_and_touch_every_accessor(file: &SourceFile) {
    let _ = file.version().and_then(|v| v.version()).map(|s| s.value());
    for include in file.includes() {
        let _ = include.path().map(|p| p.value());
    }
    for assignment in file.assignments() {
        let _ = assignment.name();
        let _ = assignment.value();
    }
    for score in file.scores() {
        let _ = score.header();
        let _ = score.layout();
        let _ = score.paper();
        let _ = score.midi();
    }
    for book in file.books() {
        let _ = book.header();
        for nested in book.scores() {
            let _ = nested.header();
        }
        for part in book.book_parts() {
            let _ = part.scores();
        }
    }
    // A full-tree walk over every category name matters more than exhaustive coverage here — see
    // the category-specific tests above for behavioural assertions.
    for node in file.syntax().descendants() {
        let _ = ChordModeChord::cast(node.clone());
        let _ = LyricMusic::cast(node);
    }
}

/// LilyPond 2.24.4 and 2.26.0 compile embedded Scheme in every property block — `\header`,
/// `\paper`, `\layout`, `\midi`, at top level and inside `\score` — with no warning, and
/// `#(set-paper-size "a5")` inside `\paper` yields an A5 page (`MediaBox` 419.53 × 595.28). It was
/// a syntax error here until generated projects wrote the Notation Reference's own paper-size
/// idiom.
#[test]
fn embedded_scheme_is_a_statement_in_every_property_block() {
    let source = "\\header {\n  #(define x 1)\n  title = \"T\"\n}\n\\paper {\n  #(set-paper-size \"a5\")\n  indent = 20\\mm\n}\n\\layout {\n  #(define y 2)\n}\n\\score {\n  { c1 }\n  \\layout { #(define z 3) }\n  \\midi { #(define w 4) }\n}\n";
    let text = Text::from_str(source).expect("valid text");
    let parsed = parse(&text);
    assert!(parsed.errors().is_empty(), "{:#?}", parsed.errors());
    let schemes = parsed
        .syntax()
        .descendants()
        .filter(|node| node.kind() == lilyparse::syntax::SyntaxKind::SchemeExpr)
        .count();
    assert_eq!(schemes, 5);
}

/// `\lyricsto "voice" \words` and `\addlyrics \words` name their lyrics; `\lyricmode \words` may
/// not. LilyPond 2.24.4 and 2.26.0 compile the first two with no warning and refuse the third with
/// `syntax error, unexpected MUSIC_IDENTIFIER` — the boundary this parser now draws too.
#[test]
fn lyricsto_and_addlyrics_accept_lyrics_by_name_and_lyricmode_does_not() {
    let accepted = "words = \\lyricmode { la la }\n\\score {\n  <<\n    \\new Voice = \"v\" { c4 d }\n    \\new Lyrics \\lyricsto \"v\" \\words\n  >>\n}\n\\score {\n  \\new Staff { c4 d } \\addlyrics \\words\n}\n";
    let text = Text::from_str(accepted).expect("valid text");
    let parsed = parse(&text);
    assert!(parsed.errors().is_empty(), "{:#?}", parsed.errors());

    let refused = "other = \\lyricmode \\words\n";
    let text = Text::from_str(refused).expect("valid text");
    assert_eq!(parse(&text).errors().len(), 1);
}

/// A context-definition modifier and its argument are one statement, so formatting keeps them on
/// one line: `\\remove Staff_performer` was rendered `\\remove` then `Staff_performer` on the next.
#[test]
fn a_context_modifier_keeps_its_argument() {
    let source = "\\layout {\n  \\context {\n    \\Staff\n    \\consists \"Ambitus_engraver\"\n    \\remove Time_signature_engraver\n  }\n}\n\\score {\n  \\new TabStaff \\with {\n    \\remove Staff_performer\n    \\consists #(lambda (context) '())\n  } { c4 }\n}\n";
    let text = Text::from_str(source).expect("valid text");
    let parsed = parse(&text);
    assert!(parsed.errors().is_empty(), "{:#?}", parsed.errors());
    let formatted = lilyparse::fmt::format(&parsed, &lilyparse::fmt::FormatOptions::default());
    assert_eq!(formatted, source);
}
