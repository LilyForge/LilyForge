// SPDX-License-Identifier: MIT OR Apache-2.0

//! The green tree: interned, immutable, position-free.
//!
//! **Owns**: [`GreenNode`] and [`GreenToken`] — ADR-0001's memory argument made concrete.
//!
//! # No absolute position, ever
//!
//! Neither type stores an absolute offset anywhere. A node's byte width is cached
//! ([`GreenNode::text_len`]) so any descendant's position is computable by summing widths on the
//! way down (`crate::syntax::red` does exactly this), but the green layer itself only ever knows
//! *how wide* something is, never *where* it is. A field that leaked an absolute offset here would
//! defeat structural sharing the moment two identical subtrees appeared at different offsets in the
//! same file — which an empty markup argument list does constantly in a real score.
//!
//! # Interning, and what "equal" means after it
//!
//! [`GreenNode`]'s [`PartialEq`] is **pointer** equality (`Arc::ptr_eq`), not structural equality.
//! This is deliberate, not a shortcut: [`crate::syntax::builder::TreeBuilder`] interns **bottom
//! up** — by the time a node's children are known, every one of them has already passed through
//! the same interning pool, so two structurally-identical children are, provably, the *same*
//! `Arc`. Comparing parents by their children's *identity* (an `O(children count)` operation) is
//! therefore exactly as correct as comparing them by full structural equality (an `O(subtree
//! size)` operation) would be — the bottom-up discipline is what makes the cheap comparison valid,
//! not an approximation of the expensive one. [`GreenToken`] follows the same reasoning: its text
//! is interned into a shared `Arc<str>` by the same builder, so two equal-text tokens are the same
//! `Arc`, and comparing `Arc<str>` pointers is `GreenToken`'s notion of equality too.
//!
//! This is also why a [`GreenNode`] or [`GreenToken`] built **without** going through
//! [`crate::syntax::builder::TreeBuilder`] — there is no public constructor that allows this, by
//! design — could not exist: interning is not optional plumbing bolted onto construction, it *is*
//! construction.

use std::sync::Arc;

use lilycore::span::TextSize;

use crate::syntax::kind::SyntaxKind;

/// One child of a [`GreenNode`]: another node, or a token.
#[derive(Debug, Clone)]
pub enum GreenChild {
    /// A nested node.
    Node(GreenNode),
    /// A leaf token.
    Token(GreenToken),
}

impl GreenChild {
    /// This child's kind, whether it is a node or a token.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        match self {
            Self::Node(node) => node.kind(),
            Self::Token(token) => token.kind(),
        }
    }

    /// This child's width in bytes.
    #[must_use]
    pub fn text_len(&self) -> TextSize {
        match self {
            Self::Node(node) => node.text_len(),
            Self::Token(token) => token.text_len(),
        }
    }
}

/// The data behind a [`GreenNode`], allocated once per distinct (kind, children) shape and shared
/// thereafter by every occurrence — see the module documentation.
#[derive(Debug)]
struct GreenNodeData {
    kind: SyntaxKind,
    children: Box<[GreenChild]>,
    text_len: TextSize,
}

/// An interned, immutable, position-free tree node: a [`SyntaxKind`] and its children.
///
/// `Clone` is `O(1)` (an `Arc` clone). Two `GreenNode`s compare equal exactly when they are the
/// same interned allocation — see the module documentation for why that is the *correct* notion
/// of equality here, not merely a cheap approximation of one.
#[derive(Debug, Clone)]
pub struct GreenNode(Arc<GreenNodeData>);

impl GreenNode {
    /// Construct a node directly from already-canonical children, without going through the
    /// interning pool.
    ///
    /// `pub(crate)`, used only by [`crate::syntax::builder::TreeBuilder`] — which *is* the
    /// interning pool — to build the actual `Arc` it will hand back (possibly newly allocated,
    /// possibly the existing interned one it found first). No other code in this crate, and
    /// nothing outside it, can construct a `GreenNode` bypassing interning.
    pub(crate) fn new_interned(kind: SyntaxKind, children: Box<[GreenChild]>) -> Self {
        let text_len = children
            .iter()
            .map(GreenChild::text_len)
            .fold(TextSize::ZERO, TextSize::saturating_add);
        Self(Arc::new(GreenNodeData {
            kind,
            children,
            text_len,
        }))
    }

    /// This node's kind.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        self.0.kind
    }

    /// This node's total width in bytes: the sum of every descendant token's text length.
    #[must_use]
    pub fn text_len(&self) -> TextSize {
        self.0.text_len
    }

    /// This node's direct children, in order.
    #[must_use]
    pub fn children(&self) -> &[GreenChild] {
        &self.0.children
    }

    /// A raw pointer identity for this node's allocation — the key
    /// [`crate::syntax::builder::TreeBuilder`]'s interning pool and its own [`PartialEq`] use.
    pub(crate) fn ptr_key(&self) -> usize {
        Arc::as_ptr(&self.0).cast::<()>() as usize
    }
}

impl PartialEq for GreenNode {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for GreenNode {}

impl std::hash::Hash for GreenNode {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.ptr_key().hash(state);
    }
}

/// An interned, immutable leaf token: a [`SyntaxKind`] and its exact source text.
///
/// Every token's text is interned uniformly through
/// [`crate::syntax::builder::TreeBuilder`]'s token pool, regardless of length — see that module's
/// documentation for why a length-based "intern only short tokens" heuristic was considered and
/// rejected. `Clone` is `O(1)`.
#[derive(Debug, Clone)]
pub struct GreenToken {
    kind: SyntaxKind,
    text: Arc<str>,
}

impl GreenToken {
    /// Construct a token directly from an already-interned text `Arc`.
    ///
    /// `pub(crate)`, used only by [`crate::syntax::builder::TreeBuilder`] — see
    /// [`GreenNode::new_interned`]'s documentation for the identical reasoning.
    pub(crate) fn new_interned(kind: SyntaxKind, text: Arc<str>) -> Self {
        Self { kind, text }
    }

    /// This token's kind.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        self.kind
    }

    /// This token's exact source text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// This token's width in bytes.
    #[must_use]
    pub fn text_len(&self) -> TextSize {
        TextSize::from_usize(self.text.len()).unwrap_or(TextSize::MAX)
    }

    /// A raw pointer identity for this token's interned text — the key
    /// [`crate::syntax::builder::TreeBuilder`]'s node-interning uses for a token child, and this
    /// type's own [`PartialEq`].
    pub(crate) fn ptr_key(&self) -> usize {
        Arc::as_ptr(&self.text).cast::<u8>() as usize
    }
}

impl PartialEq for GreenToken {
    fn eq(&self, other: &Self) -> bool {
        self.kind == other.kind && Arc::ptr_eq(&self.text, &other.text)
    }
}

impl Eq for GreenToken {}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_node_with_no_children_has_zero_width() {
        let node = GreenNode::new_interned(SyntaxKind::SourceFile, Box::new([]));
        assert_eq!(node.text_len(), TextSize::ZERO);
        assert!(node.children().is_empty());
    }

    #[test]
    fn a_nodes_width_sums_its_childrens_widths() {
        let a: Arc<str> = Arc::from("{");
        let b: Arc<str> = Arc::from("café");
        let token_a = GreenToken::new_interned(SyntaxKind::LBrace, a);
        let token_b = GreenToken::new_interned(SyntaxKind::Word, b);
        let node = GreenNode::new_interned(
            SyntaxKind::SourceFile,
            Box::new([GreenChild::Token(token_a), GreenChild::Token(token_b)]),
        );
        assert_eq!(node.text_len().to_usize(), 1 + "café".len());
    }

    #[test]
    fn two_separately_built_nodes_are_not_equal_without_interning() {
        // `GreenNode::new_interned` on its own does not deduplicate — that is
        // `TreeBuilder`'s job. Calling it twice with identical content yields two distinct
        // allocations, which is exactly the behaviour the builder's pool exists to prevent.
        let one = GreenNode::new_interned(SyntaxKind::SourceFile, Box::new([]));
        let two = GreenNode::new_interned(SyntaxKind::SourceFile, Box::new([]));
        assert_ne!(
            one, two,
            "equality here is pointer identity, not structural"
        );
    }

    #[test]
    fn a_node_equals_its_own_clone() {
        let node = GreenNode::new_interned(SyntaxKind::SourceFile, Box::new([]));
        let clone = node.clone();
        assert_eq!(node, clone);
    }
}
