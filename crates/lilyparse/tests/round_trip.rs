// SPDX-License-Identifier: MIT OR Apache-2.0

//! The corpus-wide round-trip proof, now against the real parser: for every fixture in the corpus —
//! `Compiles`, `FailsToCompile`, and `CompilesWithWarnings` alike, since round-trip must hold on
//! invalid input too — [`parse`] then reconstructing the resulting tree's text reproduces the
//! original file byte-for-byte, including its BOM (if present, added back explicitly here:
//! `lilycore::text::Text` strips it before the lexer ever sees it, per `docs/LILYPOND-GRAMMAR.md`
//! §4.2), its line endings, and its trailing bytes.
//!
//! A single parametrised loop, not one `#[test]` per fixture, so a failure names the specific
//! fixture directly, without needing a hundred-plus generated test functions. An earlier version of
//! this test drove `crate::syntax::flat::tokenize_flat`; that harness is retired (`crate::parser`'s
//! module documentation) and this test now drives the real parser instead — the property it proves
//! is unchanged.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::Corpus;
use lilyparse::parse;

#[test]
fn every_fixture_round_trips_byte_for_byte() {
    let corpus = Corpus::load().expect("the fixture corpus loads");
    assert!(!corpus.is_empty(), "the corpus must not be empty");

    let mut failures = Vec::new();
    let mut checked = 0usize;

    for fixture in corpus.all() {
        let bytes = match fixture.bytes() {
            Ok(bytes) => bytes,
            Err(error) => {
                failures.push(format!("{}: could not read fixture: {error}", fixture.id()));
                continue;
            }
        };
        let text = match Text::from_bytes(&bytes, fixture.path()) {
            Ok(text) => text,
            Err(error) => {
                failures.push(format!("{}: not valid UTF-8: {error}", fixture.id()));
                continue;
            }
        };

        let result = parse(&text);
        let root = result.syntax();
        let mut reconstructed = String::new();
        if text.has_bom() {
            reconstructed.push_str(Text::BOM);
        }
        reconstructed.push_str(&root.text());

        let original = String::from_utf8_lossy(&bytes);
        if reconstructed != original {
            failures.push(format!(
                "{}: round-trip mismatch (reconstructed {} bytes, original {} bytes)",
                fixture.id(),
                reconstructed.len(),
                bytes.len()
            ));
        }
        checked += 1;
    }

    assert!(
        checked > 100,
        "expected to check the whole 116+-fixture corpus, checked {checked}"
    );
    assert!(
        failures.is_empty(),
        "round-trip failed for {} fixture(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}
