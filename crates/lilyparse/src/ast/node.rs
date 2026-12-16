// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`AstNode`] and [`AstToken`]: the zero-copy typed views, plus the small shared traversal helpers
//! every construct in [`super::nodes`] is built from.
//!
//! # Two traits, not one
//!
//! One trait, `AstNode`, cast from a [`SyntaxNode`], is sufficient for every construct the parser
//! wraps in its own [`SyntaxKind`] — `Assignment`, `ScoreBlock`, `NoteEvent`, and so on. It is not
//! sufficient for every construct this module exposes: the parser's "flat siblings" design
//! (`crate::parser::music`'s module documentation) deliberately leaves spanner tokens (`(` `)`
//! `\( \)` `[` `]` `~` `|`), lyric syllables/hyphens/ extenders, and string literals as bare tokens
//! with no wrapping node kind of their own — wrapping them in a synthetic node would mean inventing
//! tree shapes the parser does not produce.
//!
//! [`AstToken`] is the token-level analogue, cast from a [`SyntaxToken`] instead, added here for
//! exactly that reason and documented at each call site that needs it (`StringLit`, `SpannerToken`,
//! `LyricItem`): the seam the actual tree shape requires, read rather than paraphrased.

use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

/// A zero-copy typed view over a [`SyntaxNode`] of one particular [`SyntaxKind`] (or small family
/// of kinds).
///
/// An implementor is a thin wrapper holding only the underlying [`SyntaxNode`] — never a separate,
/// owned copy of the subtree's data — so that constructing one costs nothing beyond the `cast`
/// check itself.
pub trait AstNode: Sized {
    /// Whether a node of this `kind` could possibly cast to `Self`.
    ///
    /// Total and cheap: a [`SyntaxKind`] comparison, never a parse or a tree walk. Some
    /// implementors (`Rest`, `Skip`, `DrumModeNote`) share a `SyntaxKind` with a sibling
    /// implementor (`Note`) because the grammar does not distinguish them syntactically
    /// (`crate::parser::music`'s "opaque, per finding 5" note-event doc comment); `can_cast` alone
    /// cannot tell those apart; [`AstNode::cast`] does, using the node's text, still `O(1)` and
    /// still never a parse.
    fn can_cast(kind: SyntaxKind) -> bool;

    /// Casts `node` to `Self`, or `None` if it is not (or not confidently) an instance of it.
    fn cast(node: SyntaxNode) -> Option<Self>;

    /// The underlying [`SyntaxNode`].
    fn syntax(&self) -> &SyntaxNode;
}

/// The token-level analogue of [`AstNode`] — see this module's documentation for why one is not
/// enough.
pub trait AstToken: Sized {
    /// Whether a token of this `kind` could possibly cast to `Self`. Same contract as
    /// [`AstNode::can_cast`].
    fn can_cast(kind: SyntaxKind) -> bool;

    /// Casts `token` to `Self`, or `None` if it is not one.
    fn cast(token: SyntaxToken) -> Option<Self>;

    /// The underlying [`SyntaxToken`].
    fn syntax(&self) -> &SyntaxToken;
}

/// The first direct child node of `node` that casts to `T`.
pub(super) fn child<T: AstNode>(node: &SyntaxNode) -> Option<T> {
    node.children().find_map(T::cast)
}

/// Every direct child node of `node` that casts to `T`, in source order.
pub(super) fn children<'a, T: AstNode + 'a>(node: &'a SyntaxNode) -> impl Iterator<Item = T> + 'a {
    node.children().filter_map(T::cast)
}

/// The first direct child, node or token, of `node` that casts to `T`.
pub(super) fn child_token<T: AstToken>(node: &SyntaxNode) -> Option<T> {
    node.children_with_tokens()
        .find_map(|element| match element {
            SyntaxElement::Token(token) => T::cast(token),
            SyntaxElement::Node(_) => None,
        })
}

/// Every direct child token of `node` that casts to `T`, in source order.
pub(super) fn child_tokens<'a, T: AstToken + 'a>(
    node: &'a SyntaxNode,
) -> impl Iterator<Item = T> + 'a {
    node.children_with_tokens()
        .filter_map(|element| match element {
            SyntaxElement::Token(token) => T::cast(token),
            SyntaxElement::Node(_) => None,
        })
}

/// The first direct child token of `node` with exactly `kind`, regardless of any [`AstToken`]
/// implementation — for the common case of "find the `=`", where a dedicated wrapper type would
/// be pure ceremony.
pub(super) fn token_child_of_kind(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .find_map(|element| match element {
            SyntaxElement::Token(token) if token.kind() == kind => Some(token),
            _ => None,
        })
}

/// The non-trivia direct children, node or token, of `node`'s `{ … }` body — everything strictly
/// between the first [`SyntaxKind::LBrace`] and the matching [`SyntaxKind::RBrace`] among `node`'s
/// direct children. Used by constructs (`LyricMusic`, `MarkupList`) whose body may be preceded by
/// other children (a `\lyricsto` context-name string) that must not be mistaken for body content.
/// Yields nothing if `node` has no direct `LBrace` child (a malformed, recovered construct).
pub(super) fn braced_body(node: &SyntaxNode) -> impl Iterator<Item = SyntaxElement> + '_ {
    node.children_with_tokens()
        .skip_while(|element| element.kind() != SyntaxKind::LBrace)
        .skip(1) // the '{' itself
        .take_while(|element| element.kind() != SyntaxKind::RBrace)
        .filter(|element| !is_trivia(element.kind()))
}

/// Whether `kind` is a trivia kind (whitespace, a comment, a BOM).
///
/// `crate::parser::driver::Parser::skip_trivia`/`bump` attach leading trivia to whichever node is
/// currently open — which is very often the node a positional accessor (`nth`, `skip`, `last`) is
/// being written against, since most grammar productions do not wrap their own trivia in a nested
/// node. Any accessor that locates a child by position rather than by [`AstNode`]/[`AstToken`]
/// `cast` must filter this out first, or a stray space or comment silently shifts every index by
/// one.
pub(super) fn is_trivia(kind: SyntaxKind) -> bool {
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
