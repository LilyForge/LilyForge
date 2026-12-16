// SPDX-License-Identifier: MIT OR Apache-2.0

//! The randomised differential-testing harness: `reparse` applied incrementally must produce a tree
//! structurally indistinguishable from [`parse`] applied from scratch to the edited text, for a
//! single random edit and for sequences of five to twenty of them, across the whole corpus
//! (including `errors/` — an already-invalid file receiving an edit that does not fix it must
//! reparse identically to a from-scratch parse of the edited, still-invalid text).
//!
//! "Structurally indistinguishable" is checked at two levels: every node's `(SyntaxKind,
//! TextRange)` pair, in the same pre-order position (`SyntaxNode::descendants`), and every
//! `SyntaxError`'s `(TextRange, expected)` pair — deliberately not `message`, which
//! is allowed to differ; in practice this crate's messages come from the
//! same call sites either way (`crate::incremental::reparse`'s error-reconstruction either keeps
//! an old message verbatim or takes the reentrant sub-parse's own, produced by the identical
//! grammar production), so message text is asserted equal too, as a stronger check that happens
//! to hold.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::OnceLock;

use lilycore::span::{TextRange, TextSize};
use lilycore::text::{Text, TextEdit, TextEdits};
use lilyfixtures::Corpus;
use lilyparse::incremental::reparse;
use lilyparse::parser::{parse, Parse, SyntaxError};
use lilyparse::syntax::SyntaxNode;
use proptest::prelude::*;

fn corpus() -> &'static Corpus {
    static CORPUS: OnceLock<Corpus> = OnceLock::new();
    CORPUS.get_or_init(|| Corpus::load().expect("the fixture corpus loads"))
}

/// Every valid char-boundary byte offset in `source`, including `0` and `source.len()`.
fn char_boundaries(source: &str) -> Vec<u32> {
    let mut boundaries: Vec<u32> = source
        .char_indices()
        .map(|(i, _)| u32::try_from(i).unwrap_or(u32::MAX))
        .collect();
    boundaries.push(u32::try_from(source.len()).unwrap_or(u32::MAX));
    boundaries
}

/// Maps two `[0, 1)` fractions onto a valid, ordered pair of char boundaries in `source`, and pairs
/// them with `insert` to build a single-edit [`TextEdits`] — reusing `lilycore::text`'s own
/// boundary validation (`TextEdits::new`) so this harness cannot itself generate an invalid edit,
/// by construction.
// proptest only ever hands `frac_a`/`frac_b` values in `[0, 1)`, and `boundaries.len()` is bounded
// by one fixture's byte length — nowhere near `f64`'s 52-bit mantissa or negative territory, so the
// truncation/sign-loss/precision-loss triad clippy warns about here can't actually fire.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn resolve_edit(source: &str, frac_a: f64, frac_b: f64, insert: &str) -> Option<TextEdits> {
    let boundaries = char_boundaries(source);
    if boundaries.is_empty() {
        return None;
    }
    let pick = |frac: f64| -> u32 {
        let index = ((frac * boundaries.len() as f64) as usize).min(boundaries.len() - 1);
        boundaries[index]
    };
    let (a, b) = (pick(frac_a), pick(frac_b));
    let (start, end) = if a <= b { (a, b) } else { (b, a) };
    let range = TextRange::new(TextSize::new(start), TextSize::new(end)).ok()?;
    TextEdits::new(vec![TextEdit::new(range, insert)]).ok()
}

/// Every node's `(SyntaxKind, TextRange)` in pre-order.
fn shape_of(root: &SyntaxNode) -> Vec<(lilyparse::syntax::SyntaxKind, TextRange)> {
    root.descendants()
        .map(|n| (n.kind(), n.text_range()))
        .collect()
}

/// Every error's `(TextRange, expected, message)`, sorted for order-independent comparison.
fn error_shape_of(parse: &Parse) -> Vec<(TextRange, Vec<lilyparse::lexer::TokenKind>, String)> {
    let mut shape: Vec<_> = parse
        .errors()
        .iter()
        .map(|e: &SyntaxError| (e.range, e.expected.clone(), e.message.clone()))
        .collect();
    shape.sort_by_key(|(range, _, _)| (range.start(), range.end()));
    shape
}

fn assert_structurally_equal(
    incremental: &Parse,
    scratch: &Parse,
    context: &str,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(
        incremental.syntax().text(),
        scratch.syntax().text(),
        "{}: reconstructed text differs",
        context
    );
    prop_assert_eq!(
        shape_of(&incremental.syntax()),
        shape_of(&scratch.syntax()),
        "{}: tree shape differs",
        context
    );
    prop_assert_eq!(
        error_shape_of(incremental),
        error_shape_of(scratch),
        "{}: error set differs",
        context
    );
    Ok(())
}

const INSERT_ALPHABET: &str = "[a-zA-Z0-9 {}<>\"#$%()|'`,._~\\\\-]{0,10}";

proptest! {
    #![proptest_config(ProptestConfig { cases: 500, ..ProptestConfig::default() })]

    /// The single-edit half: at least 500 randomised single edits across the corpus produce a
    /// `reparse` result structurally identical to a from-scratch `parse`.
    #[test]
    fn single_random_edit_matches_from_scratch(
        fixture_index in any::<usize>(),
        frac_a in 0.0f64..1.0,
        frac_b in 0.0f64..1.0,
        insert in INSERT_ALPHABET,
    ) {
        let fixtures = corpus().all();
        prop_assume!(!fixtures.is_empty());
        let fixture = &fixtures[fixture_index % fixtures.len()];
        let Ok(source) = fixture.text() else { return Ok(()); };
        let Ok(old_text) = Text::from_str(&source) else { return Ok(()); };
        let old_parse = parse(&old_text);
        let Some(edits) = resolve_edit(&source, frac_a, frac_b, &insert) else { return Ok(()); };
        let Ok((new_text, _map)) = old_text.apply(&edits) else { return Ok(()); };

        let incremental = reparse(&old_parse, &old_text, &edits);
        let scratch = parse(&new_text);
        assert_structurally_equal(&incremental, &scratch, fixture.id())?;
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 100, ..ProptestConfig::default() })]

    /// The sequence half: at least 100 randomised sequences of five to twenty edits, applied
    /// incrementally one after another, produce a final tree structurally identical to a single
    /// from-scratch parse of the final text. This is where mode-boundary-escalation bugs actually
    /// surface (a single-edit harness would not reliably find them).
    #[test]
    fn edit_sequence_matches_a_single_from_scratch_parse_of_the_final_text(
        fixture_index in any::<usize>(),
        steps in prop::collection::vec(
            (0.0f64..1.0, 0.0f64..1.0, INSERT_ALPHABET),
            5..20,
        ),
    ) {
        let fixtures = corpus().all();
        prop_assume!(!fixtures.is_empty());
        let fixture = &fixtures[fixture_index % fixtures.len()];
        let Ok(source) = fixture.text() else { return Ok(()); };
        let Ok(mut current_text) = Text::from_str(&source) else { return Ok(()); };
        let mut current_parse = parse(&current_text);

        for (frac_a, frac_b, insert) in &steps {
            let current_source = current_text.to_string();
            let Some(edits) = resolve_edit(&current_source, *frac_a, *frac_b, insert) else { continue };
            let Ok((next_text, _map)) = current_text.apply(&edits) else { continue };
            current_parse = reparse(&current_parse, &current_text, &edits);
            current_text = next_text;
        }

        let scratch = parse(&current_text);
        assert_structurally_equal(&current_parse, &scratch, fixture.id())?;
    }
}
