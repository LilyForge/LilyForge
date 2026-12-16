// SPDX-License-Identifier: MIT OR Apache-2.0

//! A cheap differential test over the corpus: every fixture whose declared `expectation` — already
//! verified against a real LilyPond by `lilyfixtures::verify` — is
//! `Compiles`/`CompilesWithWarnings` must parse with [`Parse::ok`], and every `FailsToCompile`
//! fixture must either parse with at least one [`SyntaxError`](lilyparse::SyntaxError) **or** be
//! one of the fixtures this crate cannot and must not flag: deliberately valid syntax with bad
//! *semantics* (`docs/LILYPOND-GRAMMAR.md` §7, ADR-0002) — a distinct outcome from a syntax error,
//! stated per fixture below rather than merged into one pass/fail bucket.
//!
//! Gated by [`require_lilypond`]: not because this test itself invokes LilyPond (the corpus's
//! declared expectations are already the LilyPond-verified ground truth, checked independently by
//! `lilyforge fixtures verify`), but so this differential check is skipped, visibly, exactly where
//! the corpus's own expectations would be unverifiable — a CI image with no LilyPond installed.
//!
//! Parses every fixture with [`parse_with_builtins`], against the newest embedded [`BuiltinDb`],
//! rather than the plain [`parse`], so the suite runs against real markup-command arity.
//!
//! The fuller differential harness — the real four-count measurement (both accept / false rejection
//! / false acceptance / both reject) against a real LilyPond invocation, not the corpus's
//! already-verified `expectation` field — is `cargo xtask measure-conformance`
//! (`xtask/src/command/measure_conformance.rs`), which publishes `docs/CONFORMANCE.md`. This test
//! stays as a cheap, `cargo test`-integrated regression gate over the same classification (its own
//! `SEMANTIC_ONLY_FAILURES` and that command's `KNOWN_LIMITATIONS` name the same fixtures, for the
//! same reasons) rather than being replaced by it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use lilycore::text::Text;
use lilyfixtures::{require_lilypond, Corpus, ExpectationKind};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::parse_with_builtins;

/// Fixtures whose declared `FailsToCompile` expectation is a **semantic** failure this crate must
/// not flag as a syntax error, per ADR-0002 (the meaning of a file cannot be determined without
/// executing Scheme, and this crate never does): a non-power-of-two duration, an out-of-range
/// time signature, an unrecognised command or pitch name, a malformed `\version` string, an empty
/// score, a Scheme value that only fails at evaluation time, and an `\include` that is
/// syntactically fine regardless of whether the target exists or cycles (`lilyproject`'s concern,
/// not the parser's, per `docs/LILYPOND-GRAMMAR.md` §7's "not deliberately modelled" list).
const SEMANTIC_ONLY_FAILURES: &[&str] = &[
    "errors/bad-duration",
    "errors/bad-time-signature",
    "errors/bad-toplevel",
    "errors/empty-score",
    "errors/invalid-version-string",
    "errors/scheme-runtime-error",
    "errors/scheme-unbound-variable",
    "errors/unknown-command",
    "errors/unknown-grob",
    "errors/unknown-pitch",
    "includes/cycle-a",
    "includes/missing-include",
];

#[test]
fn every_compiling_fixture_parses_cleanly_and_every_failure_is_explained() {
    let Some(_toolchain) = require_lilypond() else {
        return;
    };

    let db = BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0))
        .expect("2.26.0 is embedded in this crate");
    let corpus = Corpus::load().expect("the fixture corpus loads");
    let mut unexpectedly_recovered = Vec::new();
    let mut unexpectedly_clean = Vec::new();

    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        let Ok(text) = Text::from_str(&source) else {
            continue;
        };
        let result = parse_with_builtins(&text, Some(db));
        let id = fixture.id();

        match fixture.metadata().expectation.kind() {
            ExpectationKind::Compiles => {
                if !result.ok() {
                    unexpectedly_recovered.push(format!(
                        "{id}: expected Parse::ok(), got {} error(s): {:#?}",
                        result.errors().len(),
                        result.errors()
                    ));
                }
            }
            // Deliberately unchecked either way: real LilyPond's warning may be purely semantic
            // (an unknown grob property — no SyntaxError expected) or may be exactly the
            // token-level recovery case
            // (`syntax/stray-tokens-in-sequence` — three SyntaxErrors are the *correct*, intended
            // outcome, one per recovered token, and compilation still "proceeds"). The two are not
            // distinguishable from the manifest alone, and both are correct parser behaviour.
            ExpectationKind::CompilesWithWarnings => {}
            ExpectationKind::FailsToCompile => {
                let is_semantic_only = SEMANTIC_ONLY_FAILURES.contains(&id);
                if result.ok() && !is_semantic_only {
                    unexpectedly_clean.push(format!(
                        "{id}: fails to compile but lilyparse reported no SyntaxError, and it is \
                         not listed in SEMANTIC_ONLY_FAILURES — either the parser has a gap, or \
                         this fixture belongs in that list with a stated reason"
                    ));
                }
            }
        }
    }

    assert!(
        unexpectedly_recovered.is_empty(),
        "{} fixture(s) that should compile produced a SyntaxError:\n{}",
        unexpectedly_recovered.len(),
        unexpectedly_recovered.join("\n")
    );
    assert!(
        unexpectedly_clean.is_empty(),
        "{} fixture(s) that should fail to compile parsed with no SyntaxError:\n{}",
        unexpectedly_clean.len(),
        unexpectedly_clean.join("\n")
    );
}

/// [`SEMANTIC_ONLY_FAILURES`] must itself stay in sync with the corpus: every id it names must
/// exist and must actually be declared `FailsToCompile`, so the list cannot silently go stale as
/// fixtures are renamed or reclassified.
#[test]
fn semantic_only_failures_list_names_real_fails_to_compile_fixtures() {
    let corpus = Corpus::load().expect("the fixture corpus loads");
    for id in SEMANTIC_ONLY_FAILURES {
        let fixture = corpus.get(id).unwrap_or_else(|| {
            panic!("{id} is listed in SEMANTIC_ONLY_FAILURES but does not exist")
        });
        assert_eq!(
            fixture.metadata().expectation.kind(),
            ExpectationKind::FailsToCompile,
            "{id} is listed in SEMANTIC_ONLY_FAILURES but is not declared FailsToCompile"
        );
    }
}
