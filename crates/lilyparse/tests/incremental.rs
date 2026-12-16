// SPDX-License-Identifier: MIT OR Apache-2.0

//! Targeted `reparse` acceptance tests, one scenario at a time, before the randomised differential
//! harness (`tests/differential_incremental.rs`) sweeps the corpus. Each test states exactly what
//! it is proving, since a passing randomised test alone would not tell a future reader *which*
//! hazard a regression here reintroduced.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyparse::parser::parse;
use lilyparse::syntax::SyntaxKind;

fn text(s: &str) -> Text {
    Text::from_str(s).expect("valid text")
}

fn edit_at(at: u32, delete: u32, insert: &str) -> TextEdits {
    let range = TextRange::new(TextSize::new(at), TextSize::new(at + delete)).expect("valid range");
    TextEdits::single(TextEdit::new(range, insert))
}

fn kinds(node: &lilyparse::syntax::SyntaxNode) -> Vec<SyntaxKind> {
    node.descendants().map(|n| n.kind()).collect()
}

#[test]
fn a_single_character_edit_matches_a_from_scratch_parse() {
    let old_source = "{ c4 d4 e4 f4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // Replace "d4" with "g4": bytes 5..7.
    let edits = edit_at(5, 2, "g4");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);

    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
    assert_eq!(incremental.errors().len(), scratch.errors().len());
}

#[test]
fn an_edit_far_from_a_subtree_reuses_its_exact_green_allocation() {
    let old_source = "{ c4 d4 e4 f4 }\n\\score { { c4 } }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // The second top-level construct (the `\score` block) is untouched by an edit inside the
    // first. Its green allocation must be the *same* one (pointer-identical), not merely equal.
    let old_score_green = old_parse
        .top_level()
        .into_iter()
        .nth(1)
        .expect("a second top-level construct")
        .green()
        .clone();

    let edits = edit_at(2, 1, "x");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);

    let new_score_green = incremental
        .top_level()
        .into_iter()
        .nth(1)
        .expect("still a second top-level construct")
        .green()
        .clone();

    assert_eq!(
        old_score_green, new_score_green,
        "GreenNode's PartialEq is pointer identity (crate::syntax::green's own doc) — this must \
         be the *same* allocation, not a re-parsed-but-equal one"
    );
}

#[test]
fn inserting_a_whole_new_top_level_construct_still_matches_from_scratch() {
    let old_source = "{ c4 d4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // Insert a brand new top-level `\score` block after the first construct — this cannot be
    // scoped to any existing node, so it must escalate to a full reparse, and still be correct.
    let edits = edit_at(9, 0, "\n\\score { { d4 } }");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn deleting_a_closing_brace_escalates_correctly() {
    let old_source = "{ c4 d4 } { e4 f4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // Delete the first sequence's closing '}' (byte 8): the first sequence now swallows the
    // second one's opening. Reparsing just the first `{ c4 d4 }` in isolation must be detected as
    // invalid (the reentrant attempt would stop short of consuming what a real parse would).
    let edits = edit_at(8, 1, "");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
    assert_eq!(incremental.errors().len(), scratch.errors().len());
}

#[test]
fn opening_an_unterminated_scheme_region_escalates_via_mode_depth() {
    let old_source = "{ c4 #(+ 1 2) d4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // Delete the scheme datum's closing ')': the region never closes within the (assumed)
    // boundary of the note event/scheme expr — the mode-depth check must catch this.
    let edits = edit_at(12, 1, "");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn turning_a_terminated_block_comment_into_an_unterminated_one_escalates() {
    let old_source = "{ c4 %{ comment %} d4 }\n\\score { { e4 } }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    // Delete the comment's closing '%}' — the comment now swallows the rest of the file's
    // remaining bytes within whatever bounded window a reentrant attempt is given.
    let close = old_source.find("%}").expect("the comment closer");
    let edits = edit_at(u32::try_from(close).unwrap(), 2, "");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn an_empty_edit_list_is_a_no_op() {
    let old_source = "{ c4 d4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);
    let edits = TextEdits::empty();
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    assert_eq!(incremental.syntax().text(), old_source);
    assert_eq!(
        incremental.syntax().green().clone(),
        old_parse.syntax().green().clone(),
        "a no-op edit must reuse the exact old tree"
    );
}

#[test]
fn an_edit_spanning_the_entire_file_matches_from_scratch() {
    let old_source = "{ c4 d4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);
    let edits = edit_at(
        0,
        u32::try_from(old_source.len()).unwrap(),
        "\\version \"2.24.0\"\n{ e4 f4 g4 }",
    );
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);
    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn an_edit_on_a_utf8_multi_byte_boundary_matches_from_scratch() {
    // `docs/LILYPOND-GRAMMAR.md`'s own Unicode fixtures are exercised by the differential harness;
    // this is the minimal, self-contained case: editing right after a multi-byte character inside
    // a markup string.
    let old_source = "\\markup \"caf\u{e9} au lait\"\n{ c4 }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);
    let boundary = old_source
        .find(" au")
        .expect("a boundary right after the multi-byte char");
    let edits = edit_at(u32::try_from(boundary).unwrap(), 0, "!!");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);
    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn editing_inside_a_score_block_still_matches_from_scratch() {
    // `\score` bodies are an atomic reentry unit (this crate's documented scope boundary — see
    // `crate::incremental::reparse`'s module docs); this proves that boundary is still correct,
    // even though it is coarser than descending further would be.
    let old_source = "\\score { { c4 d4 e4 } \\layout { } }";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);
    let at = u32::try_from(old_source.find("d4").unwrap()).unwrap();
    let edits = edit_at(at, 2, "g4");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);
    assert_eq!(incremental.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
}

#[test]
fn sequential_edits_compose_correctly() {
    let old_source = "{ c4 d4 e4 f4 g4 }";
    let old_text = text(old_source);
    let mut current_text = old_text.clone();
    let mut current_parse = parse(&current_text);

    let steps: &[(u32, u32, &str)] = &[(2, 2, "x4"), (0, 0, "\\version \"2.24.0\"\n"), (7, 0, "!")];
    for &(at, delete, insert) in steps {
        let edits = edit_at(at, delete, insert);
        let next = lilyparse::incremental::reparse(&current_parse, &current_text, &edits);
        let (next_text, _map) = current_text.apply(&edits).expect("edit applies");
        current_parse = next;
        current_text = next_text;
    }

    let scratch = parse(&current_text);
    assert_eq!(current_parse.syntax().text(), scratch.syntax().text());
    assert_eq!(kinds(&current_parse.syntax()), kinds(&scratch.syntax()));
}

/// The no-panic contract, exercised over the whole corpus with a battery of small edits at varied
/// positions — the deterministic complement to the randomised proptest harness.
#[test]
fn an_edit_that_closes_the_enclosing_block_early_matches_from_scratch() {
    // Found by `tests/differential_incremental.rs`'s single-edit property, and pinned here per
    // `.gitignore`'s note on seed files: the hazard is a closing delimiter *arriving* inside a
    // block, which ends that block earlier than the old tree says it ends.
    //
    // Replacing `c4` with `}` gives `{ } ^\markup { … } d4 }`. A from-scratch parse ends the
    // `SequentialMusic` at the new brace — it spans `{ }` alone — and the file's original closing
    // brace is left over at the end as an error. The reparse used to keep the old block's full
    // extent and bury the new brace inside it as an error child, because the reentrant sub-parse
    // of that one child produced an error node of exactly the same byte length as the note it
    // replaced, which satisfied the length check for entirely the wrong reason.
    let old_source =
        "\\version \"2.24.0\"\n{ c4 ^\\markup { \\number #(number->string 42) } d4 }\n";
    let old_text = text(old_source);
    let old_parse = parse(&old_text);

    let edits = edit_at(20, 2, "}");
    let incremental = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);

    let (new_text, _map) = old_text.apply(&edits).expect("edit applies");
    let scratch = parse(&new_text);

    assert_eq!(kinds(&incremental.syntax()), kinds(&scratch.syntax()));
    assert_eq!(incremental.syntax().text(), scratch.syntax().text());

    // And specifically: the block really does stop at the inserted brace, rather than the
    // assertion above passing because both sides are wrong in the same way.
    let block = scratch
        .syntax()
        .descendants()
        .find(|n| n.kind() == SyntaxKind::SequentialMusic)
        .expect("the file has a sequential-music block");
    assert_eq!(block.text(), "{ }");
}

#[test]
fn reparse_never_panics_over_the_whole_corpus() {
    let corpus = lilyfixtures::Corpus::load().expect("corpus loads");
    for fixture in corpus.select(&lilyfixtures::FixtureFilter::new()) {
        let Ok(source) = fixture.text() else { continue };
        let Ok(old_text) = Text::from_str(&source) else {
            continue;
        };
        let old_parse = parse(&old_text);
        let len = u32::try_from(source.len()).unwrap_or(u32::MAX);
        for at in [0, len / 4, len / 2, (len * 3) / 4, len] {
            for (delete, insert) in [(0u32, "x"), (1, ""), (0, "%{"), (0, "#(")] {
                let at = at.min(len);
                let delete = delete.min(len - at);
                let Ok(range) = TextRange::new(TextSize::new(at), TextSize::new(at + delete))
                else {
                    continue;
                };
                // Only accept boundary-valid edits; an off-boundary one is caller error this
                // crate does not need to defend against (NFR) and `TextEdits`/`Text::apply` would
                // reject it before `reparse` ever saw it.
                let Ok(edits) = TextEdits::new(vec![TextEdit::new(range, insert)]) else {
                    continue;
                };
                if old_text.apply(&edits).is_err() {
                    continue;
                }
                let _ = lilyparse::incremental::reparse(&old_parse, &old_text, &edits);
            }
        }
    }
}
