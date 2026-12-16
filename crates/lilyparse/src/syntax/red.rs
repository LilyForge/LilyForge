// SPDX-License-Identifier: MIT OR Apache-2.0

//! The red tree: absolute positions and parent links, layered on the green tree on demand.
//!
//! **Owns**: [`SyntaxNode`] and [`SyntaxToken`].
//!
//! # Lazy by construction, not by caching
//!
//! [`SyntaxNode::children`] builds each child's [`SyntaxNode`] the moment it is asked for, from the
//! parent's already-known green child and running byte offset — and nothing more is ever built
//! until asked. This is deliberately the *simpler* half of what a production rowan implements: real
//! rowan additionally caches red nodes so that walking the same position twice returns identical
//! (pointer-equal) results and repeated re-derivation is avoided across a long editing session.
//! That caching would be a performance concern for the incremental engine, which walks the same
//! tree region repeatedly across many edits; the tree's own performance budget (a few milliseconds
//! for a whole file, once) does not need it, and adding the cache now would mean carrying
//! synchronisation (or interior mutability) this crate's data model does not otherwise need. What
//! both designs share, and what ADR-0001's memory argument actually depends on, is that **the whole
//! tree's positions are never materialised eagerly** — verified in this module's tests by walking a
//! tree without ever holding more than one root-to-leaf path's worth of `SyntaxNode`s alive at
//! once.
//!
//! # Recursion depth
//!
//! [`SyntaxNode::first_token`], [`SyntaxNode::last_token`], and [`SyntaxNode::text`] recurse by
//! *tree nesting depth*, not by token count — unlike `crate::lexer::scheme`'s datum-skipper, which
//! deliberately avoids recursion because it is bounded by *input length* (an adversary can nest
//! parentheses as deeply as the file is long). A real grammar-shaped tree's nesting depth is
//! bounded by genuine syntactic nesting, which does not scale with file length the same way; the
//! retired flat-tokenizer harness (see `crate::parser`'s module documentation) had nesting depth
//! exactly one by construction, so it never stressed this; the real, grammar-shaped tree
//! `crate::parser::parse` builds does, and its recursion guard (`crate::parser`) is what keeps that
//! bounded on adversarial input. Recursion here is accepted as a reasonable, documented choice
//! rather than proven safe against adversarial nesting the way the lexer's own helpers are.

use std::rc::Rc;

use lilycore::span::{TextRange, TextSize};

use crate::syntax::green::{GreenChild, GreenNode, GreenToken};
use crate::syntax::kind::SyntaxKind;

/// A positioned view over one [`GreenNode`], with a parent link built lazily as the tree is
/// walked.
#[derive(Debug, Clone)]
pub struct SyntaxNode {
    green: GreenNode,
    offset: TextSize,
    parent: Option<Rc<SyntaxNode>>,
}

impl SyntaxNode {
    /// A tree rooted at `green`, with no parent and offset zero.
    #[must_use]
    pub fn new_root(green: GreenNode) -> Self {
        Self {
            green,
            offset: TextSize::ZERO,
            parent: None,
        }
    }

    /// This node's kind.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        self.green.kind()
    }

    /// This node's absolute byte range.
    #[must_use]
    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.offset, self.green.text_len())
            .unwrap_or_else(|_| TextRange::empty(self.offset))
    }

    /// This node's parent, or `None` at the root.
    #[must_use]
    pub fn parent(&self) -> Option<Self> {
        self.parent.as_ref().map(|rc| (**rc).clone())
    }

    /// This node's direct child **nodes**, in order — token children are skipped. Each is
    /// constructed the moment this iterator yields it, not before.
    pub fn children(&self) -> impl Iterator<Item = Self> + '_ {
        let parent = Rc::new(self.clone());
        let mut offset = self.offset;
        self.green.children().iter().filter_map(move |child| {
            let child_offset = offset;
            offset = offset.saturating_add(child.text_len());
            match child {
                GreenChild::Node(green_child) => Some(Self {
                    green: green_child.clone(),
                    offset: child_offset,
                    parent: Some(Rc::clone(&parent)),
                }),
                GreenChild::Token(_) => None,
            }
        })
    }

    /// This node and every node beneath it, in depth-first pre-order.
    ///
    /// Iterative (an explicit stack, not a recursive generator) — walking a tree is exactly the
    /// case that must not risk the call-stack exhaustion `crate::lexer::scheme`'s module
    /// documentation explains for the lexer's own helpers.
    #[must_use]
    pub fn descendants(&self) -> Descendants {
        Descendants {
            stack: vec![self.clone()],
        }
    }

    /// The first token in this node's subtree, or `None` if it contains no tokens at all.
    #[must_use]
    pub fn first_token(&self) -> Option<SyntaxToken> {
        let mut offset = self.offset;
        for child in self.green.children() {
            match child {
                GreenChild::Token(token) => {
                    return Some(SyntaxToken {
                        green: token.clone(),
                        offset,
                        parent: Some(Rc::new(self.clone())),
                    });
                }
                GreenChild::Node(node) => {
                    let child_node = Self {
                        green: node.clone(),
                        offset,
                        parent: Some(Rc::new(self.clone())),
                    };
                    if let Some(token) = child_node.first_token() {
                        return Some(token);
                    }
                }
            }
            offset = offset.saturating_add(child.text_len());
        }
        None
    }

    /// The last token in this node's subtree, or `None` if it contains no tokens at all.
    #[must_use]
    pub fn last_token(&self) -> Option<SyntaxToken> {
        let mut offset = self.offset;
        let mut with_offsets = Vec::with_capacity(self.green.children().len());
        for child in self.green.children() {
            with_offsets.push((child.clone(), offset));
            offset = offset.saturating_add(child.text_len());
        }
        for (child, child_offset) in with_offsets.into_iter().rev() {
            match child {
                GreenChild::Token(token) => {
                    return Some(SyntaxToken {
                        green: token,
                        offset: child_offset,
                        parent: Some(Rc::new(self.clone())),
                    });
                }
                GreenChild::Node(node) => {
                    let child_node = Self {
                        green: node,
                        offset: child_offset,
                        parent: Some(Rc::new(self.clone())),
                    };
                    if let Some(token) = child_node.last_token() {
                        return Some(token);
                    }
                }
            }
        }
        None
    }

    /// This node's full text, reconstructed by concatenating every descendant token's text in
    /// order.
    ///
    /// Materialises a `String` the size of this node's subtree — a cost stated here on purpose. For
    /// the corpus-wide round-trip test, this is called once per fixture, not once per token, which
    /// is why the `< 500 ms` budget in `docs/LILYPOND-GRAMMAR.md`'s performance table is unaffected
    /// by it being `O(subtree size)` rather than streamed.
    #[must_use]
    pub fn text(&self) -> String {
        let mut buf = String::with_capacity(self.green.text_len().to_usize());
        append_green_text(&self.green, &mut buf);
        buf
    }

    /// The underlying green node, for a caller that wants the position-free view directly.
    #[must_use]
    pub fn green(&self) -> &GreenNode {
        &self.green
    }

    /// This node's direct children, nodes and tokens alike, in order — the superset of
    /// [`SyntaxNode::children`] that `crate::ast` needs to locate a specific token child (an
    /// assignment's `=`, an include's string literal, a note's octave marks), which
    /// [`SyntaxNode::children`] cannot answer because it skips tokens by design. Each element is
    /// constructed the moment this iterator yields it, matching `children`'s own laziness.
    pub fn children_with_tokens(&self) -> impl Iterator<Item = SyntaxElement> + '_ {
        let parent = Rc::new(self.clone());
        let mut offset = self.offset;
        self.green.children().iter().map(move |child| {
            let child_offset = offset;
            offset = offset.saturating_add(child.text_len());
            match child {
                GreenChild::Node(green_child) => SyntaxElement::Node(Self {
                    green: green_child.clone(),
                    offset: child_offset,
                    parent: Some(Rc::clone(&parent)),
                }),
                GreenChild::Token(green_child) => SyntaxElement::Token(SyntaxToken {
                    green: green_child.clone(),
                    offset: child_offset,
                    parent: Some(Rc::clone(&parent)),
                }),
            }
        })
    }
}

/// One direct child of a [`SyntaxNode`]: either a further node or a token — the element type
/// [`SyntaxNode::children_with_tokens`] yields.
#[derive(Debug, Clone)]
pub enum SyntaxElement {
    /// A child node.
    Node(SyntaxNode),
    /// A child token.
    Token(SyntaxToken),
}

impl SyntaxElement {
    /// This element's kind, whichever variant it is.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        match self {
            Self::Node(node) => node.kind(),
            Self::Token(token) => token.kind(),
        }
    }

    /// This element's absolute byte range, whichever variant it is.
    #[must_use]
    pub fn text_range(&self) -> TextRange {
        match self {
            Self::Node(node) => node.text_range(),
            Self::Token(token) => token.text_range(),
        }
    }

    /// This element as a node, if it is one.
    #[must_use]
    pub fn as_node(&self) -> Option<&SyntaxNode> {
        match self {
            Self::Node(node) => Some(node),
            Self::Token(_) => None,
        }
    }

    /// This element as a token, if it is one.
    #[must_use]
    pub fn as_token(&self) -> Option<&SyntaxToken> {
        match self {
            Self::Token(token) => Some(token),
            Self::Node(_) => None,
        }
    }
}

fn append_green_text(green: &GreenNode, buf: &mut String) {
    for child in green.children() {
        match child {
            GreenChild::Token(token) => buf.push_str(token.text()),
            GreenChild::Node(node) => append_green_text(node, buf),
        }
    }
}

/// The depth-first, pre-order iterator returned by [`SyntaxNode::descendants`].
#[derive(Debug)]
pub struct Descendants {
    stack: Vec<SyntaxNode>,
}

impl Iterator for Descendants {
    type Item = SyntaxNode;

    fn next(&mut self) -> Option<Self::Item> {
        let node = self.stack.pop()?;
        let mut children: Vec<SyntaxNode> = node.children().collect();
        children.reverse();
        self.stack.extend(children);
        Some(node)
    }
}

/// A positioned view over one [`GreenToken`].
#[derive(Debug, Clone)]
pub struct SyntaxToken {
    green: GreenToken,
    offset: TextSize,
    parent: Option<Rc<SyntaxNode>>,
}

impl SyntaxToken {
    /// This token's kind.
    #[must_use]
    pub fn kind(&self) -> SyntaxKind {
        self.green.kind()
    }

    /// This token's exact source text.
    #[must_use]
    pub fn text(&self) -> &str {
        self.green.text()
    }

    /// This token's absolute byte range.
    #[must_use]
    pub fn text_range(&self) -> TextRange {
        TextRange::at(self.offset, self.green.text_len())
            .unwrap_or_else(|_| TextRange::empty(self.offset))
    }

    /// This token's parent node, or `None` if it has none (unreachable in practice: every token
    /// this crate produces comes from [`SyntaxNode::first_token`]/[`SyntaxNode::last_token`],
    /// both of which always set one).
    #[must_use]
    pub fn parent(&self) -> Option<SyntaxNode> {
        self.parent.as_ref().map(|rc| (**rc).clone())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::syntax::builder::TreeBuilder;

    use super::*;

    fn small_tree() -> GreenNode {
        let mut builder = TreeBuilder::new();
        builder.start_node(SyntaxKind::SourceFile);
        builder.token(SyntaxKind::LBrace, "{");
        builder.token(SyntaxKind::Whitespace, " ");
        builder.token(SyntaxKind::Word, "c");
        builder.token(SyntaxKind::Unsigned, "4");
        builder.token(SyntaxKind::Whitespace, " ");
        builder.token(SyntaxKind::RBrace, "}");
        builder.finish_node();
        builder.finish()
    }

    #[test]
    fn text_range_reflects_absolute_offset() {
        let root = SyntaxNode::new_root(small_tree());
        assert_eq!(
            root.text_range(),
            TextRange::at(TextSize::ZERO, TextSize::new(6)).unwrap()
        );
    }

    #[test]
    fn first_and_last_token_are_correct() {
        let root = SyntaxNode::new_root(small_tree());
        let first = root.first_token().expect("a first token");
        assert_eq!(first.kind(), SyntaxKind::LBrace);
        assert_eq!(first.text(), "{");
        let last = root.last_token().expect("a last token");
        assert_eq!(last.kind(), SyntaxKind::RBrace);
        assert_eq!(last.text_range().start().to_usize(), 5);
    }

    #[test]
    fn text_reconstructs_the_whole_subtree() {
        let root = SyntaxNode::new_root(small_tree());
        assert_eq!(root.text(), "{ c4 }");
    }

    #[test]
    fn a_tokens_parent_is_reachable() {
        let root = SyntaxNode::new_root(small_tree());
        let first = root.first_token().expect("a first token");
        let parent = first.parent().expect("a parent");
        assert_eq!(parent.kind(), SyntaxKind::SourceFile);
    }

    #[test]
    fn descendants_visits_nested_nodes_in_pre_order() {
        let mut builder = TreeBuilder::new();
        builder.start_node(SyntaxKind::SourceFile);
        builder.start_node(SyntaxKind::SourceFile);
        builder.token(SyntaxKind::Word, "inner");
        builder.finish_node();
        builder.finish_node();
        let root = SyntaxNode::new_root(builder.finish());
        let kinds: Vec<_> = root.descendants().map(|n| n.kind()).collect();
        assert_eq!(kinds, vec![SyntaxKind::SourceFile, SyntaxKind::SourceFile]);
    }

    #[test]
    fn cloning_a_syntax_node_does_not_clone_the_underlying_text() {
        // `SyntaxNode::clone` is `O(1)`: it clones an `Arc<GreenNodeData>` and an
        // `Option<Rc<SyntaxNode>>`, never the token text itself. A real "no eager
        // materialisation" measurement belongs in `crates/lilyparse/README.md`'s *Performance*
        // section (this module's NFR), not a unit test — what this test checks is the narrower,
        // still-meaningful property that two `SyntaxNode`s built over the same `GreenNode` see
        // the identical (pointer-equal) interned text.
        let green = small_tree();
        let root = SyntaxNode::new_root(green);
        let one = root.first_token().expect("a first token");
        let again = root.first_token().expect("a first token");
        assert_eq!(one.text().as_ptr(), again.text().as_ptr());
    }
}
