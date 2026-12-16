// SPDX-License-Identifier: MIT OR Apache-2.0

//! Error recovery's central claim, demonstrated rather than merely documented: two
//! cascading-recovery fixtures, each asserting the specific, bounded set of diagnostics LilyForge
//! now produces, in contrast with the cascade real LilyPond produces for the same input (recorded
//! in each test's own commentary, reproduced with `LANG=C LC_ALL=C lilypond -dno-point-and-click`)
//! — plus the token-level recovery case and the markup-arity non-swallowing case.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::syntax::SyntaxKind;
use lilyparse::{parse, parse_with_builtins};

/// The embedded database backing the two markup-arity tests below — real, extracted markup-command
/// arity. Embedded data, not a live LilyPond, so these tests need no `require_lilypond` gate.
fn builtins() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
        .expect("2.26.0 is embedded in this crate")
}

fn parse_fixture(id: &str) -> lilyparse::Parse {
    let corpus = Corpus::load().expect("the fixture corpus loads");
    let fixture = corpus
        .get(id)
        .unwrap_or_else(|| panic!("fixture {id} exists in the corpus"));
    let source = fixture.text().expect("fixture is readable UTF-8");
    let text = Text::from_str(&source).expect("valid text");
    parse(&text)
}

/// Real LilyPond 2.26.0 on `music = { c4 d4 e4` followed by `\score { { g4 a b c } }`:
///
/// ```text
/// error: syntax error, unexpected \score, expecting '}'
/// fatal error: failed files
/// ```
///
/// One diagnostic, and the second, entirely valid `\score` is **never reached** — it is not parsed,
/// not reported on, nothing. This is the first cascading-recovery scenario.
#[test]
fn unbalanced_toplevel_brace_recovers_with_exactly_one_diagnostic_and_reaches_the_next_score() {
    let result = parse_fixture("errors/unbalanced-brace-toplevel-cascade");

    assert_eq!(
        result.errors().len(),
        1,
        "expected exactly one diagnostic, got {:#?}",
        result.errors()
    );
    assert!(
        result.errors()[0].message.contains("'}'"),
        "the diagnostic should name the missing closing brace: {}",
        result.errors()[0].message
    );

    // Unlike real LilyPond, the second `\score` is reached and produces a well-formed sibling
    // node — not nested inside the first, unclosed one.
    let top_level = result.top_level();
    assert_eq!(
        top_level.len(),
        3,
        "\\version, then two sibling \\score blocks"
    );
    assert_eq!(top_level[0].kind(), SyntaxKind::Version);
    assert_eq!(top_level[1].kind(), SyntaxKind::ScoreBlock);
    assert_eq!(top_level[2].kind(), SyntaxKind::ScoreBlock);
    assert!(
        top_level[2].text().contains("g4"),
        "the second score's own music must be present: {}",
        top_level[2].text()
    );
}

/// Real LilyPond 2.26.0 on `music = { c4 d4 e4` followed by `\score { \music }`:
///
/// ```text
/// error: syntax error, unexpected \score
/// error: unknown command: `\music'
/// error: string outside of text script or \lyricmode
/// error: syntax error, unexpected end of input
/// ```
///
/// Four diagnostics, only the first of which points anywhere near the actual mistake — the unclosed
/// `{` is what breaks the assignment, which is why `\music` is never bound, which is what makes the
/// second and third diagnostics nonsensical restatements of the same root cause. This is the second
/// cascading-recovery scenario: the canonical argument for tracking assignments with a
/// synchronisation set rather than free-running until the grammar hits a dead end.
#[test]
fn unbalanced_brace_in_assignment_recovers_with_exactly_one_diagnostic() {
    let result = parse_fixture("errors/unbalanced-brace-in-assignment-cascade");

    assert_eq!(
        result.errors().len(),
        1,
        "expected exactly one diagnostic (real LilyPond produces four for this input), got {:#?}",
        result.errors()
    );
    assert!(
        result.errors()[0].message.contains("'}'"),
        "the diagnostic should name the missing closing brace: {}",
        result.errors()[0].message
    );

    let top_level = result.top_level();
    assert_eq!(
        top_level.len(),
        3,
        "\\version, the assignment, then \\score"
    );
    assert_eq!(top_level[0].kind(), SyntaxKind::Version);
    assert_eq!(top_level[1].kind(), SyntaxKind::Assignment);
    assert_eq!(top_level[2].kind(), SyntaxKind::ScoreBlock);
}

/// Real LilyPond 2.26.0 on `{ c4 d4 @@@ e4 f4 }`: three separate "Ignoring non-music expression"
/// **warnings**, one per stray `@`, and compilation proceeds — `e4 f4` are still ordinary notes.
/// LilyForge reproduces this shape, one `ErrorNode` per bad token, parsing continuing within the
/// same [`SyntaxKind::SequentialMusic`] rather than aborting it.
#[test]
fn stray_tokens_recover_within_the_sequence_one_error_node_per_token() {
    let result = parse_fixture("syntax/stray-tokens-in-sequence");

    assert_eq!(
        result.errors().len(),
        3,
        "one diagnostic per stray '@', got {:#?}",
        result.errors()
    );
    for error in result.errors() {
        assert!(
            error.message.contains('@'),
            "each diagnostic should name the stray character: {}",
            error.message
        );
    }

    let top_level = result.top_level();
    assert_eq!(top_level.len(), 2, "\\version, then the sequence");
    let sequence = &top_level[1];
    assert_eq!(sequence.kind(), SyntaxKind::SequentialMusic);

    let child_kinds: Vec<SyntaxKind> = sequence.children().map(|child| child.kind()).collect();
    let error_nodes = child_kinds
        .iter()
        .filter(|&&kind| kind == SyntaxKind::ErrorNode)
        .count();
    let note_events = child_kinds
        .iter()
        .filter(|&&kind| kind == SyntaxKind::NoteEvent)
        .count();
    assert_eq!(
        error_nodes, 3,
        "one ErrorNode per stray '@': {child_kinds:?}"
    );
    assert_eq!(
        note_events, 4,
        "c4 d4 e4 f4 must all still be ordinary notes: {child_kinds:?}"
    );

    // Every byte is still represented — recovery does not lose the surrounding music.
    assert!(result.syntax().text().contains("e4 f4"));
}

/// `\bold`'s arity is known (exactly one markup argument), so `\bold "x" \italic "y"` — two markup
/// commands placed where one might, on a heuristic, be mistaken for swallowing the other's argument
/// — parses as two independent [`SyntaxKind::MarkupCommandCall`]s, each with exactly one argument,
/// never one four-token blob.
#[test]
fn bold_does_not_swallow_a_following_unrelated_markup_command() {
    let source = r#"\version "2.24.0"
{ c4^\markup { \bold "x" \italic "y" } }
"#;
    let text = Text::from_str(source).expect("valid text");
    let result = parse_with_builtins(&text, Some(builtins()));
    assert!(
        result.ok(),
        "well-formed markup should not recover: {:#?}",
        result.errors()
    );

    let calls: Vec<_> = result
        .syntax()
        .descendants()
        .filter(|node| node.kind() == SyntaxKind::MarkupCommandCall)
        .collect();
    assert_eq!(calls.len(), 2, "\\bold and \\italic are two separate calls");
    assert!(calls[0].text().starts_with("\\bold"));
    assert!(calls[0].text().contains('x') && !calls[0].text().contains('y'));
    assert!(calls[1].text().starts_with("\\italic"));
    assert!(calls[1].text().contains('y') && !calls[1].text().contains('x'));
}

/// The other half: a markup command [`BuiltinDb`] does not recognise falls back to the honest
/// zero-argument rule rather than a guess — the *following* markup item is parsed as its own,
/// independent sibling, not silently absorbed.
#[test]
fn an_unlisted_markup_command_takes_no_arguments_by_the_honest_fallback() {
    let source = r#"\version "2.24.0"
{ c4^\markup { \someUnknownMarkupCommand "not swallowed" } }
"#;
    let text = Text::from_str(source).expect("valid text");
    let result = parse_with_builtins(&text, Some(builtins()));
    assert!(
        result.ok(),
        "recovered unexpectedly: {:#?}",
        result.errors()
    );

    let call = result
        .syntax()
        .descendants()
        .find(|node| node.kind() == SyntaxKind::MarkupCommandCall)
        .expect("one MarkupCommandCall");
    assert_eq!(
        call.text(),
        "\\someUnknownMarkupCommand",
        "an unknown command must not consume the string that follows it as an argument"
    );
}
