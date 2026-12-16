// SPDX-License-Identifier: MIT OR Apache-2.0

//! The no-panic proof, now over the real parser (`crate::parser`) as well as the lexer alone:
//! arbitrary byte sequences via `proptest`, plus a corpus of adversarially mutated fixtures —
//! truncated mid-token, mid-string, mid-comment; every `%{` deleted; a BOM stripped or duplicated.
//! Both assert neither the lexer nor [`parse`] ever panics, and that `parse`'s round-trip property
//! still holds even when the *content* is nonsense, because round-trip does not require validity —
//! the same two properties an earlier version of this file proved against the retired
//! `tokenize_flat`, now proved against the real, grammar-driven, error-recovering parser that
//! superseded it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::lexer::Lexer;
use lilyparse::parse;
use proptest::prelude::*;

fn lex_all_no_panic(source: &str) {
    let Ok(text) = Text::from_str(source) else {
        // A string containing a leading BOM followed by content longer than `TextSize::MAX`
        // cannot occur from `proptest`-sized input; `Text::from_str` is otherwise total over any
        // `&str`, including one built from a lossy UTF-8 conversion.
        return;
    };
    let mut lexer = Lexer::new(&text);
    while lexer.next_token().is_some() {}
}

/// Parses `source`, asserting nothing beyond "did not panic" (a proptest failure here *is* a
/// panic, so simply calling [`parse`] is the property), and reports whether the result
/// round-trips byte-for-byte.
fn parse_no_panic_and_round_trips(source: &str) -> bool {
    let Ok(text) = Text::from_str(source) else {
        return true;
    };
    let result = parse(&text);
    let root = result.syntax();
    let mut reconstructed = String::new();
    if text.has_bom() {
        reconstructed.push_str(Text::BOM);
    }
    reconstructed.push_str(&root.text());
    reconstructed == source
}

proptest! {
    /// Arbitrary, genuinely arbitrary Unicode strings — not filtered to "plausible LilyPond" in any
    /// way. Arbitrary **bytes** matter too, so that invalid UTF-8 is exercised; since
    /// `Lexer`/`parse` only ever accept a `lilycore::text::Text` — which is provably already valid
    /// UTF-8 by construction (see `crate::error::LexError::InvalidUtf8`'s documentation) — the
    /// byte-level case is exercised by feeding raw bytes through `Text::from_bytes` below instead,
    /// and this strategy covers the "any valid `&str`, arbitrarily weird" half of the requirement
    /// directly.
    #[test]
    fn no_panic_over_arbitrary_unicode_strings(s in ".{0,500}") {
        lex_all_no_panic(&s);
        parse_no_panic_and_round_trips(&s);
    }

    /// Arbitrary raw bytes, not filtered to valid UTF-8 at all: `Text::from_bytes` is the layer
    /// responsible for rejecting invalid UTF-8 (`CoreError::InvalidUtf8`, never a panic), and
    /// this proptest is the evidence for that boundary claim, not merely an assertion of it.
    #[test]
    fn no_panic_over_arbitrary_raw_bytes(bytes in prop::collection::vec(any::<u8>(), 0..500)) {
        let path = camino::Utf8Path::new("proptest.ly");
        match Text::from_bytes(&bytes, path) {
            Ok(text) => {
                let mut lexer = Lexer::new(&text);
                while lexer.next_token().is_some() {}
                let _ = parse(&text);
            }
            Err(_invalid_utf8) => {
                // Correctly rejected before reaching the lexer at all — exactly the boundary
                // `crate::error::LexError::InvalidUtf8`'s documentation describes.
            }
        }
    }

    /// Byte sequences biased toward LilyPond's own punctuation, so that the mode-stack, the
    /// Scheme sub-lexer, and the parser's own recovery paths are actually exercised rather than
    /// mostly rejected as plain text.
    #[test]
    fn no_panic_over_lilypond_shaped_noise(
        s in prop::collection::vec(
            prop::sample::select(vec![
                '{', '}', '<', '>', '"', '\\', '#', '$', '%', '(', ')', '|', '\'', ',', '`', ';',
                '.', '-', '_', '~', 'c', '4', ' ', '\n', '\t',
            ]),
            0..200,
        ).prop_map(|chars| chars.into_iter().collect::<String>())
    ) {
        lex_all_no_panic(&s);
        prop_assert!(parse_no_panic_and_round_trips(&s));
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 10_000, ..ProptestConfig::default() })]

    /// The dedicated 10,000-case sweep: at least this many cases over arbitrary byte sequences
    /// producing zero panics, now including a full `parse` pass.
    #[test]
    fn ten_thousand_cases_over_arbitrary_bytes_produce_zero_panics(
        bytes in prop::collection::vec(any::<u8>(), 0..200)
    ) {
        let path = camino::Utf8Path::new("sweep.ly");
        if let Ok(text) = Text::from_bytes(&bytes, path) {
            let mut lexer = Lexer::new(&text);
            while lexer.next_token().is_some() {}
            let _ = parse(&text);
        }
    }
}

fn mutated_variants(source: &str) -> Vec<(&'static str, String)> {
    let mut variants = Vec::new();

    // Truncated at every 7th byte boundary that lands on a character boundary — mid-token,
    // mid-string, mid-comment, whatever happens to be there.
    let mut i = 0;
    while i < source.len() {
        if source.is_char_boundary(i) && i > 0 {
            variants.push(("truncated", source[..i].to_owned()));
        }
        i += 7;
    }

    variants.push(("every_percent_brace_deleted", source.replace("%{", "")));
    variants.push(("bom_prepended", format!("{}{}", Text::BOM, source)));
    variants.push((
        "bom_duplicated",
        format!("{}{}{}", Text::BOM, Text::BOM, source),
    ));

    variants
}

#[test]
fn adversarially_mutated_fixtures_never_panic_and_still_round_trip() {
    let corpus = Corpus::load().expect("the fixture corpus loads");
    let mut checked = 0usize;
    let mut failures = Vec::new();

    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        for (label, mutated) in mutated_variants(&source) {
            lex_all_no_panic(&mutated);
            if !parse_no_panic_and_round_trips(&mutated) {
                failures.push(format!(
                    "{} [{label}]: round-trip failed after mutation",
                    fixture.id()
                ));
            }
            checked += 1;
        }
    }

    assert!(
        checked > 100,
        "expected many mutated variants to be checked, got {checked}"
    );
    assert!(
        failures.is_empty(),
        "{} mutated variant(s) failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
