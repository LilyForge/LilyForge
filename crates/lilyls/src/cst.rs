// SPDX-License-Identifier: MIT OR Apache-2.0

//! Small CST-walking helpers `lilyparse::syntax` does not itself provide (it exposes
//! `children()`, `children_with_tokens()` and single-step `parent()`, deliberately minimal — see
//! that crate's own rustdoc) and that more than one of this crate's per-document queries need to
//! find "the token under the cursor."

use lilycore::span::TextSize;
use lilyparse::syntax::{SyntaxElement, SyntaxNode, SyntaxToken};

/// The token whose range contains `offset`, or — at a boundary shared by two tokens, or at end of
/// file — the token immediately before it. `None` only for an empty document.
pub(crate) fn token_at_offset(node: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let mut candidate = None;
    for element in node.children_with_tokens() {
        let range = element.text_range();
        if range.start() <= offset && offset <= range.end() {
            candidate = Some(element);
            if offset < range.end() {
                break;
            }
        }
    }
    match candidate? {
        SyntaxElement::Token(token) => Some(token),
        SyntaxElement::Node(child) => token_at_offset(&child, offset),
    }
}
