// SPDX-License-Identifier: MIT OR Apache-2.0

//! The canonical, CST-based formatter.
//!
//! **Owns**: [`FormatOptions`], [`format()`], [`format_range`]. See `style` for which node kinds
//! this formatter independently lays out and the bounded scope that implies, and
//! [`idempotence`] for the property test proving that formatting twice is the same as formatting
//! once, over the whole fixture corpus.
//!
//! # Never changes meaning, by construction
//!
//! [`format()`]/[`format_range`] rewrite only [`crate::syntax::SyntaxKind::Whitespace`] token
//! **text** — never a comment's, a note's, a string's or any other token's content, never the order
//! of tokens, and never their count (no token is inserted or deleted, only the whitespace tokens
//! already present are rewritten, wider or narrower). Since every semantic computation in
//! [`crate::semantic`] and [`crate::music`] is built by walking the typed [`crate::ast`] layer,
//! which already filters trivia out before it ever sees a token (`crate::ast::node`'s own
//! `is_trivia` filtering), meaning-preservation is a property of this design rather than something
//! checked after the fact — `tests/format_semantics.rs` measures it over the corpus regardless,
//! rather than relying on that argument alone.

mod format;
pub mod idempotence;
mod style;

use lilycore::text::TextEdits;

use crate::parser::Parse;

pub use style::is_breakable_container;

/// The formatter's one configuration surface: no per-call parameter proliferates beyond this
/// struct. `lilyforge fmt` and `lilyls` both build one from `lilycore::config`'s layered
/// configuration rather than threading a long parameter list of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FormatOptions {
    /// The column a line should not exceed where a construct can be broken to avoid it.
    ///
    /// Never enforced by truncating or otherwise corrupting output: a construct that cannot be
    /// broken to fit (a single token, or content this formatter's bounded scope — see `style`'s
    /// documentation — does not independently break) simply exceeds it.
    pub max_width: u32,
    /// Spaces per indent level. `docs/FORMATTING.md` grounds the default in two independent
    /// sources: the corpus's own convention and LilyPond's shipped `ly/engraver-init.ly`, both
    /// two-space.
    pub indent_width: u32,
}

impl Default for FormatOptions {
    /// `max_width: 100` (this ecosystem's own `rustfmt.toml` already chooses 100 for every other
    /// language in this workspace; `docs/FORMATTING.md` records this as precedent, not a rule
    /// LilyPond source itself dictates — no such convention exists to cite for `.ly` files, so the
    /// nearest real one already governing this repository is used rather than an arbitrary
    /// number), `indent_width: 2`.
    fn default() -> Self {
        Self {
            max_width: 100,
            indent_width: 2,
        }
    }
}

/// Format the whole of `parse` canonically.
///
/// Never fails, including on a `parse` that recovered from a syntax error (`crate::parser`'s own
/// `SyntaxKind::ErrorNode`s are rendered like any other node — their own tokens verbatim, their
/// surrounding whitespace canonicalised like any other node's — so a file with one syntax error
/// nearby is still formatted everywhere else, per this module's own *Error handling*).
#[must_use]
pub fn format(parse: &Parse, options: &FormatOptions) -> String {
    format::render_file(&parse.syntax(), *options)
}

/// Format only the smallest enclosing renderable unit containing `range` — the nearest ancestor
/// that is either one of `style`'s breakable containers or a direct top-level child of the
/// source file — and return the single [`lilycore::text::TextEdit`] that replaces exactly that
/// unit's own span with its canonical rendering.
///
/// Returns an empty [`TextEdits`] if `range` matches nothing in the tree (an empty file).
#[must_use]
pub fn format_range(
    parse: &Parse,
    range: lilycore::span::TextRange,
    options: &FormatOptions,
) -> TextEdits {
    format::render_range(&parse.syntax(), range, *options)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    fn formatted(source: &str) -> String {
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        format(&parsed, &FormatOptions::default())
    }

    #[test]
    fn a_flat_block_stays_on_one_line() {
        assert_eq!(formatted("{ c4 d4 e4 }"), "{ c4 d4 e4 }\n");
    }

    #[test]
    fn a_multi_line_block_is_reindented_canonically() {
        let out = formatted("{\nc4\n    d4\n}\n");
        assert_eq!(out, "{\n  c4\n  d4\n}\n");
    }

    #[test]
    fn nesting_indents_by_one_level_per_breakable_container() {
        let out = formatted("{\n\\new Staff {\nc4\n}\n}\n");
        assert_eq!(out, "{\n  \\new Staff {\n    c4\n  }\n}\n");
    }

    #[test]
    fn a_missing_trailing_newline_is_added() {
        assert_eq!(formatted("{ c4 }"), "{ c4 }\n");
    }

    /// Stated precisely: `{ c4\nd4 }` easily fits on one line under the default 100-column width,
    /// but the author already broke it between two direct children, so that break survives rather
    /// than being collapsed back onto one line.
    #[test]
    fn a_break_between_direct_children_survives_even_though_it_would_fit_on_one_line() {
        let out = formatted("{ c4\nd4 }");
        assert_eq!(out, "{\n  c4\n  d4\n}\n");
    }

    #[test]
    fn leading_blank_lines_are_dropped_and_trailing_ones_collapsed() {
        let out = formatted("\n\n{ c4 }\n\n\n");
        assert_eq!(out, "{ c4 }\n");
    }

    #[test]
    fn a_line_comment_inside_a_block_forces_it_broken_and_never_swallows_the_next_token() {
        let out = formatted("{ c4 % hi\nd4 }");
        assert_eq!(out, "{\n  c4 % hi\n  d4\n}\n");
    }

    #[test]
    fn an_identifier_opening_an_output_definition_keeps_its_own_line() {
        let source = "\\layout {\n\\base\nindent = 0\n}\n";
        let out = formatted(source);
        assert_eq!(out, "\\layout {\n  \\base\n  indent = 0\n}\n");
        assert_eq!(formatted(&out), out);
    }

    #[test]
    fn a_block_comment_can_stay_inline() {
        assert_eq!(formatted("{ c4 %{ note %} d4 }"), "{ c4 %{ note %} d4 }\n");
    }

    #[test]
    fn an_over_width_block_is_broken_one_item_per_line() {
        let text = Text::from_str(&format!("{{ {} }}", "c4 ".repeat(40))).expect("valid text");
        let parsed = parse(&text);
        let options = FormatOptions {
            max_width: 20,
            ..FormatOptions::default()
        };
        let out = format(&parsed, &options);
        assert!(out.contains("{\n"), "{out}");
        // Every item ends up on its own line: as many newlines as notes.
        assert_eq!(out.matches("c4\n").count(), 40);
    }

    #[test]
    fn format_range_produces_one_edit_covering_the_smallest_enclosing_block() {
        let source = "{ \\new Staff {\nc4\n} }\n";
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        // A range inside `c4`.
        let start = source.find("c4").expect("present");
        let range = lilycore::span::TextRange::at(
            lilycore::span::TextSize::new(u32::try_from(start).unwrap()),
            lilycore::span::TextSize::new(2),
        )
        .unwrap();
        let edits = format_range(&parsed, range, &FormatOptions::default());
        assert_eq!(edits.len(), 1);
    }

    /// The counterpart for `--range`: a selection landing mid-construct (here, inside `NoteHead` in
    /// an already-multi-line, raggedly-indented `\new Staff` block) is extended to the smallest
    /// *enclosing* breakable unit and reformatted as a whole — never a partial-token edit — leaving
    /// everything outside that unit's own span untouched.
    #[test]
    fn a_selection_mid_construct_is_extended_to_its_enclosing_block_and_reindented() {
        let source = "{\n\\new Staff {\n   c4\n\t   d4\n}\n}\n";
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        let start = source.find("d4").expect("present");
        let range = lilycore::span::TextRange::at(
            lilycore::span::TextSize::new(u32::try_from(start).unwrap()),
            lilycore::span::TextSize::new(1),
        )
        .unwrap();

        let edits = format_range(&parsed, range, &FormatOptions::default());
        assert_eq!(edits.len(), 1);
        let edit = edits.as_slice()[0].clone();

        // Extended to the *innermost* enclosing breakable unit — the `{ c4 d4 }` music body, a
        // whole music expression, per the "not arbitrary partial tokens" rule — not to the
        // whole `\new Staff { … }` construct (which is not itself independently breakable; its
        // preamble is generic, per `crate::fmt::style`'s own documented scope) and not to the
        // whole file.
        let inner_start = source
            .match_indices('{')
            .nth(1)
            .map(|(index, _)| index)
            .expect("the music body's own `{`");
        let last_close = source.rfind('}').expect("a closing brace");
        let inner_end = source[..last_close]
            .rfind('}')
            .expect("the music body's own `}`");
        assert_eq!(edit.range.start().to_usize(), inner_start);
        assert_eq!(edit.range.end().to_usize(), inner_end + 1);
        // Indented as if the whole file had been formatted: this body sits one breakable-
        // container level inside the outer `{ }`, so its items are at two levels (four spaces)
        // and its own closing brace at one (two spaces) — not naively re-based to depth zero.
        assert_eq!(edit.new_text, "{\n    c4\n    d4\n  }");

        // Applying it changes only that span — the surrounding `\new Staff { … }` and outer
        // block's own (untouched) original formatting survives around it.
        let (new_text, _) = text.apply(&edits).expect("a well-formed edit set");
        assert_eq!(
            new_text.to_string(),
            "{\n\\new Staff {\n    c4\n    d4\n  }\n}\n"
        );
    }
}
