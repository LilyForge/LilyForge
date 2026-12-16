// SPDX-License-Identifier: MIT OR Apache-2.0

//! Pitch resolution: the real, language-aware answer to what the syntax layer defers.
//!
//! # The seam to the syntax layer
//!
//! The lexer and parser refuse to hard-code a note-name table, and leave `ast::Note::classify`'s
//! `NoteKind::Pitch` as a syntax-only best guess: a note-mode word that is not `r`/`R`/`s`/`S` is
//! *assumed* to be a pitch, without checking it actually names one. [`resolve_pitch`] is the real
//! check, against the [`crate::builtins::schema::PitchNameTable`] this crate's `BuiltinDb`
//! extracted from a real installation. A word that fails to resolve is not an error raised here —
//! it is a semantic fact (`None`), exactly the shape [`crate::diagnostics`] turns into a
//! diagnostic.

use lilycore::span::TextSize;

use crate::ast::{AstNode, LanguageDirective};
use crate::builtins::schema::PitchNameTable;
use crate::music::Rational;
use crate::syntax::SyntaxNode;

/// A resolved pitch: octave, notename and alteration, matching `ly:make-pitch`'s own shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct Pitch {
    /// The octave, in LilyPond's internal numbering (`c` unmarked is octave `-1`; each `'` adds
    /// one, each `,` subtracts one).
    pub octave: i32,
    /// The notename: `0` for c, `1` for d, … `6` for b, in the seven-step diatonic scale every
    /// language's table shares.
    pub notename: i32,
    /// The alteration, in whole tones: `0` natural, `1/2` sharp, `-1/2` flat, `1/4`/`-1/4` for
    /// quarter-tones, and so on for any language whose table defines them.
    pub alteration: Rational,
}

/// LilyPond's own default language, when no `\language` directive has been seen.
///
/// **Verified against** `scm/lily/define-note-names.scm`: `nederlands` is documented there as
/// "LilyPond's default language" and is the first table the file defines.
pub const DEFAULT_LANGUAGE: &str = "nederlands";

/// Resolve a note-mode word to a pitch under `table`.
///
/// Returns `None` if `word` does not appear in `table` — a normal, expected outcome (a typo, or a
/// word valid in a different language than the one active here), carried as semantic data rather
/// than raised as an error.
#[must_use]
pub fn resolve_pitch(word: &str, table: &PitchNameTable) -> Option<Pitch> {
    table.get(word).copied()
}

/// Every `\language` directive in one file's tree, in source order, for resolving which language
/// is active at any given position.
///
/// Built from a single file's tree; scoped correctly across an `\include` boundary by threading
/// [`LanguageTimeline::active_at_end`] from one file into the next
/// [`LanguageTimeline::starting_from`] call, in the order
/// `crate::db::Snapshot::compilation_unit_closure` already establishes — this type does not know
/// about `FileId` or the query engine itself, keeping the module boundary `docs/ARCHITECTURE.md`
/// §3.6 draws between the semantic model and the incremental host.
#[derive(Debug, Clone)]
pub struct LanguageTimeline {
    initial: String,
    /// `(position of the directive, language it sets)`, sorted by position.
    changes: Vec<(TextSize, String)>,
}

impl LanguageTimeline {
    /// Build a timeline for `root`, starting from [`DEFAULT_LANGUAGE`].
    #[must_use]
    pub fn new(root: &SyntaxNode) -> Self {
        Self::starting_from(root, DEFAULT_LANGUAGE)
    }

    /// Build a timeline for `root`, starting from `initial` — the language carried over from a
    /// preceding file in the same compilation unit, or [`DEFAULT_LANGUAGE`] for the first one.
    #[must_use]
    pub fn starting_from(root: &SyntaxNode, initial: &str) -> Self {
        let mut changes: Vec<(TextSize, String)> = root
            .descendants()
            .filter_map(LanguageDirective::cast)
            .filter_map(|directive| {
                let language = directive.language()?.value();
                Some((directive.syntax().text_range().start(), language))
            })
            .collect();
        // `descendants()` is depth-first pre-order, which is already source order for a tree with
        // no overlapping ranges — sorted explicitly regardless, since correctness here must not
        // depend on that traversal detail.
        changes.sort_by_key(|(position, _)| *position);
        Self {
            initial: initial.to_owned(),
            changes,
        }
    }

    /// The language active at `position`: the most recent `\language` directive at or before it,
    /// or this timeline's starting language if none has been seen yet.
    #[must_use]
    pub fn active_at(&self, position: TextSize) -> &str {
        self.changes
            .iter()
            .rev()
            .find(|(change_position, _)| *change_position <= position)
            .map_or(self.initial.as_str(), |(_, language)| language.as_str())
    }

    /// The language active at the end of this file — what the next file in the compilation unit's
    /// closure should be built [`LanguageTimeline::starting_from`].
    #[must_use]
    pub fn active_at_end(&self) -> &str {
        self.changes
            .last()
            .map_or(self.initial.as_str(), |(_, language)| language.as_str())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    fn table(entries: &[(&str, Pitch)]) -> PitchNameTable {
        PitchNameTable(
            entries
                .iter()
                .map(|(name, pitch)| ((*name).to_owned(), *pitch))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    fn c_natural() -> Pitch {
        Pitch {
            octave: -1,
            notename: 0,
            alteration: Rational::from_integer(0),
        }
    }

    #[test]
    fn a_known_spelling_resolves() {
        let table = table(&[("c", c_natural())]);
        assert_eq!(resolve_pitch("c", &table), Some(c_natural()));
    }

    #[test]
    fn an_unknown_spelling_resolves_to_none_not_an_error() {
        let table = table(&[("c", c_natural())]);
        assert_eq!(resolve_pitch("do", &table), None);
    }

    #[test]
    fn a_mid_file_language_directive_changes_resolution_for_subsequent_words_only() {
        let source = "\\version \"2.24.0\"\n{ c4 }\n\\language \"italiano\"\n{ do4 }\n";
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let timeline = LanguageTimeline::new(&parse_result.syntax());

        let before_directive = TextSize::from(0);
        let after_directive = TextSize::from(u32::try_from(source.len()).unwrap());
        assert_eq!(timeline.active_at(before_directive), DEFAULT_LANGUAGE);
        assert_eq!(timeline.active_at(after_directive), "italiano");
        assert_eq!(timeline.active_at_end(), "italiano");
    }

    #[test]
    fn no_directive_at_all_stays_on_the_starting_language() {
        let source = "{ c4 d4 }\n";
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let timeline = LanguageTimeline::new(&parse_result.syntax());
        assert_eq!(timeline.active_at_end(), DEFAULT_LANGUAGE);
    }
}
