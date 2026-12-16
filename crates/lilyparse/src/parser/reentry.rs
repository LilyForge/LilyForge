// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reentrant single-construct parsing: the narrow bridge `crate::incremental` needs to reparse just
//! one top-level item or one music item in isolation, reusing exactly the grammar productions the
//! whole-file parser already calls rather than a second, parallel implementation.
//!
//! # Why this lives inside `crate::parser`
//!
//! Every grammar production below [`crate::parser::parse`] is private or `pub(super)` to this
//! module tree by design (`crate::parser`'s own module documentation: one real parser, not two).
//! `crate::incremental` needs to invoke exactly three of them —
//! [`super::structure`]'s top-level dispatch, [`super::music`]'s music-item dispatch, and
//! [`super::structure`]'s value dispatch — without widening their visibility to the whole crate.
//! This module is that one seam: [`Parser::parse_top_level_item`] was widened from private to
//! `pub(super)` for exactly this (see its own doc comment), and [`Parser::parse_music_item`]/
//! [`Parser::parse_value`] already were.
//!
//! # Which node kinds this is safe to reenter for
//!
//! Every kind [`ReentryPoint::TopLevelItem`]/[`ReentryPoint::MusicItem`]/[`ReentryPoint::Value`] can produce is always
//! reached at ambient `Mode::LilyPond`, lexer depth one — **never** from inside a `\markup`/
//! `\lyricmode`/`\chordmode`/`\figuremode`/`\drummode`/embedded-Scheme region, none of which this
//! bridge (or `crate::incremental`'s descent, which stops at the boundary of one of those
//! constructs rather than ever looking inside it) reenters. That restriction is what makes
//! starting a fresh [`Parser`] — whose [`crate::lexer::Lexer`] always begins at depth one — a
//! *correct* way to reparse the given text, not merely a fast one: a lexer resumed at the wrong
//! ambient mode would tokenise differently than the real, whole-file lex did.

use lilycore::text::Text;

use crate::syntax::green::GreenNode;

use super::driver::{Parse, Parser};
use super::recovery::SyntaxError;

/// Which grammar entry point [`reparse_one`] should reenter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReentryPoint {
    /// A direct child of [`crate::syntax::SyntaxKind::SourceFile`] —
    /// [`Parser::parse_top_level_item`].
    TopLevelItem,
    /// A child reached through [`Parser::parse_music_item`]'s dispatch: a sequence's item, a
    /// `\repeat`/`\alternative`/`\tuplet`/`\new` body item, and so on.
    MusicItem,
    /// A node-shaped right-hand side reached through [`Parser::parse_value`]'s dispatch: an
    /// `identifier = value` assignment's own value, when that value is itself a
    /// [`crate::syntax::SyntaxKind::SequentialMusic`]/[`crate::syntax::SyntaxKind::SimultaneousMusic`]/
    /// [`crate::syntax::SyntaxKind::MarkupExpr`]/[`crate::syntax::SyntaxKind::SchemeExpr`] rather
    /// than a bare token. `crate::incremental`'s descent only ever selects a node-shaped child as
    /// a candidate in the first place, so a bare-token value is never reached through this path.
    Value,
}

/// The result of a [`reparse_one`] call: the resulting tree, plus the signal
/// `crate::incremental` checks before trusting it — see that module's documentation for exactly
/// why it indicates the assumed boundary is no longer valid when `false`.
#[derive(Debug)]
pub(crate) struct ReentryAttempt {
    /// The reparsed construct, standalone — its root is whatever single node or token sequence
    /// the dispatch produced, not wrapped in a synthetic `SourceFile`.
    pub(crate) parse: Parse,
    /// Whether the lexer's mode stack was back at depth one — the base `Mode::LilyPond` frame,
    /// nothing left open — once parsing finished. `false` means some mode this construct opened
    /// (an embedded Scheme region, most concretely) was never closed within the text given, which
    /// can only happen if the edit changed how much text this construct actually needs.
    pub(crate) ended_at_base_depth: bool,
}

/// Parses `text` as exactly one construct, reentering the grammar at `entry` rather than at
/// [`crate::parser::parse`]'s whole-file [`Parser::parse_source_file`].
///
/// `text` is assumed to hold exactly one construct's worth of source with no leading trivia —
/// `crate::incremental`'s own extraction guarantees this: a node's
/// [`crate::syntax::SyntaxNode::text_range`] never includes trivia that precedes it, because
/// every grammar production calls `skip_trivia` *before* `start_node`, which attaches leading
/// trivia to the enclosing node instead. [`TreeBuilder::finish`](crate::syntax::builder::TreeBuilder::finish)'s
/// own documentation is what makes calling the dispatcher directly (with no wrapping `start_node`
/// of this bridge's own) produce exactly the dispatched construct as the tree's root: the single
/// outermost `finish_node` has nothing left open to attach to, so it becomes the result directly.
#[must_use]
pub(crate) fn reparse_one(text: &Text, entry: ReentryPoint) -> ReentryAttempt {
    // No `BuiltinDb` here: incremental reparsing only ever follows a whole-file `parse` (never
    // `parse_with_builtins`) in this crate's current design (`crate::incremental`'s own
    // documentation), so the single construct being reentered here resolves markup arity the same
    // honest-fallback way the original whole-file parse did.
    let mut parser = Parser::new(text, None);
    match entry {
        ReentryPoint::TopLevelItem => parser.parse_top_level_item(),
        ReentryPoint::MusicItem => parser.parse_music_item(),
        ReentryPoint::Value => parser.parse_value(),
    }
    let ended_at_base_depth = parser.current_depth() == 1;
    ReentryAttempt {
        parse: parser.finish(),
        ended_at_base_depth,
    }
}

/// Rebuilds a [`Parse`] from a spliced green tree and a reconstructed error list — the
/// constructor `crate::incremental`'s final splice step needs, since [`Parse`]'s fields are
/// private to [`super::driver`] by design.
#[must_use]
pub(crate) fn parse_from_parts(green: GreenNode, errors: Vec<SyntaxError>) -> Parse {
    Parse::from_parts(green, errors)
}
