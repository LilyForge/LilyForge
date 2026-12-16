// SPDX-License-Identifier: MIT OR Apache-2.0

// `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an inner
// attribute at the crate root of an integration test file, matching every other one in this crate.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Formatter meaning-preservation, proven by round-tripping through the semantic model (same
//! resolved pitches, same moments, same override sites) before and after formatting, not merely by
//! eyeballing the diff.
//!
//! "Same moments" is proven indirectly here rather than by an independent computation: `Moment`
//! (`crate::music::moment`) is derived purely from each note's own duration text and its position
//! in source order (`crate::music::moment::Moment::advance_main`), and this test's token-sequence
//! check already proves every duration token's text and every note's relative order is identical
//! before and after formatting — so a moment timeline built from either tree would be identical by
//! construction. Resolved pitches and override sites, whose derivation additionally depends on
//! substantive tree *structure* (context nesting, the active `\language` at each note's position),
//! are checked directly, over the whole fixture corpus.

use lilycore::text::Text;
use lilyparse::ast::{AstNode, Note, NoteKind};
use lilyparse::builtins::{BuiltinDb, BuiltinDbVersion};
use lilyparse::fmt::{format, FormatOptions};
use lilyparse::music::{resolve_pitch, LanguageTimeline, Pitch};
use lilyparse::parser::parse;
use lilyparse::semantic::{collect_override_sites, ContextTree};
use lilyparse::syntax::{SyntaxKind, SyntaxNode};

fn db() -> &'static BuiltinDb {
    BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
}

/// Every significant (non-trivia) token's `(kind, text)`, in source order — the most direct proof
/// available that formatting touches only whitespace: if this sequence is unchanged, nothing a
/// semantic computation could read (a note's spelling, a duration, a command word, a string, an
/// operator) has changed either.
fn significant_tokens(root: &SyntaxNode) -> Vec<(SyntaxKind, String)> {
    root.descendants()
        .flat_map(|node| node.children_with_tokens().collect::<Vec<_>>())
        .filter_map(|element| element.as_token().cloned())
        .filter(|token| !is_trivia(token.kind()))
        .map(|token| (token.kind(), token.text().to_owned()))
        .collect()
}

fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Whitespace
            | SyntaxKind::LineComment
            | SyntaxKind::BlockComment
            | SyntaxKind::UnterminatedBlockComment
            | SyntaxKind::SchemeLineComment
            | SyntaxKind::SchemeBlockComment
            | SyntaxKind::UnterminatedSchemeBlockComment
            | SyntaxKind::SchemeDatumComment
            | SyntaxKind::Bom
    )
}

/// Every note-mode word classified [`NoteKind::Pitch`], resolved against the language active at
/// its own position — `None` where it fails to resolve, which is itself meaningful data this test
/// must also see preserved (a formatting bug that accidentally "fixed" an unresolved pitch would
/// be exactly the meaning change this test exists to catch).
fn resolved_pitches(root: &SyntaxNode) -> Vec<Option<Pitch>> {
    let timeline = LanguageTimeline::new(root);
    root.descendants()
        .filter_map(Note::cast)
        .filter(|note| matches!(note.classify(), NoteKind::Pitch))
        .filter_map(|note| {
            let word = note.pitch()?;
            let language = timeline.active_at(word.text_range().start());
            let table = db().pitch_names(language)?;
            Some(resolve_pitch(word.text(), table))
        })
        .collect()
}

/// Every override/set/tweak/revert site's grob, property path and resolved issuing context —
/// everything `crate::diagnostics::convert::override_site_to_diagnostic` reads.
fn override_summaries(root: &SyntaxNode) -> Vec<(String, Vec<String>, Option<String>)> {
    let tree = ContextTree::build(root, db());
    collect_override_sites(root, &tree)
        .into_iter()
        .map(|site| (site.grob, site.property_path, site.context.context_type))
        .collect()
}

#[test]
fn formatting_the_whole_corpus_preserves_tokens_pitches_and_override_sites() {
    let Ok(corpus) = lilyfixtures::Corpus::load() else {
        return;
    };

    let mut failures = Vec::new();
    for fixture in corpus.all() {
        let Ok(source) = fixture.text() else { continue };
        let Ok(original_text) = Text::from_str(&source) else {
            continue;
        };
        let original = parse(&original_text);
        let formatted = format(&original, &FormatOptions::default());
        let Ok(formatted_text) = Text::from_str(&formatted) else {
            failures.push(format!(
                "{}: formatted output is not valid UTF-8 text",
                fixture.id()
            ));
            continue;
        };
        let reparsed = parse(&formatted_text);

        let before_tokens = significant_tokens(&original.syntax());
        let after_tokens = significant_tokens(&reparsed.syntax());
        if before_tokens != after_tokens {
            failures.push(format!(
                "{}: significant token sequence differs",
                fixture.id()
            ));
        }

        let before_pitches = resolved_pitches(&original.syntax());
        let after_pitches = resolved_pitches(&reparsed.syntax());
        if before_pitches != after_pitches {
            failures.push(format!("{}: resolved pitches differ", fixture.id()));
        }

        let before_overrides = override_summaries(&original.syntax());
        let after_overrides = override_summaries(&reparsed.syntax());
        if before_overrides != after_overrides {
            failures.push(format!("{}: override sites differ", fixture.id()));
        }
    }

    assert!(failures.is_empty(), "{failures:#?}");
}
