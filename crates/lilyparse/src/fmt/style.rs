// SPDX-License-Identifier: MIT OR Apache-2.0

//! Per-mode style rules: which node kinds are breakable containers, and the pure, bottom-up
//! computation of which of them must render **broken** (one direct item per line) rather than
//! **flat** (one line).
//!
//! # The scope this formatter covers, stated plainly
//!
//! Only **breakable containers** — the kinds [`is_breakable_container`] names, each delimited by
//! `{ }` or `<< >>` — participate in this formatter's break preservation and width-driven
//! wrapping. A line break the author introduced somewhere else (mid-`\override` statement, inside
//! a chord's pitch list, inside a property path) is not preserved; that whitespace is
//! canonicalised to a single space like any other inline gap. This is the bounded, documented
//! scope `docs/FORMATTING.md` states: extending break-awareness to every construct is future
//! work, not a defect of this one. Two constructs are handled specially regardless of scope,
//! because getting them wrong would corrupt the file rather than merely reformat it plainly:
//!
//! - A [`SyntaxKind::LineComment`] anywhere forces every breakable-container ancestor broken —
//!   the comment consumes to end of line, so it can never sit inside a single-line rendering.
//! - A [`SyntaxKind::SchemeExpr`] is rendered **verbatim, opaque** (ADR-0002: this crate never
//!   parses Scheme's own grammar), so it never independently decides to break, but if its own raw
//!   text already contains a newline, that still forces its container broken, for the same
//!   embed-a-newline-inside-one-line reason as a comment.
//!
//! # Why the width check uses an *estimated*, not exact, starting column
//!
//! The decision computed here is a pure, bottom-up function of the tree alone — deliberately, so
//! that it is stable (and therefore idempotent, see `crate::fmt::idempotence`) without needing a
//! prior rendering pass to know exactly which column a node starts at. The starting column is
//! approximated as `breakable-container nesting depth × indent width`, which is exact whenever a
//! breakable container is itself the first thing on its line (the overwhelmingly common case,
//! since a broken container's items are indented flush) and an *underestimate* otherwise (a
//! container that shares its line with preceding preamble tokens). An underestimate only ever
//! makes this formatter keep something flat that a perfectly column-accurate implementation might
//! have broken — it never causes an actual output line to render past `max_width` by more than
//! that preamble's own width, and never produces invalid output either way (`crate::fmt::format`'s
//! own rule: exceed the width rather than corrupt the file).

use rustc_hash::FxHashMap;

use crate::fmt::FormatOptions;
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

/// Whether `kind` is a `{ }`/`<< >>`-delimited construct whose direct items this formatter may
/// lay out one per line. See this module's own documentation for the scope this implies.
///
/// `pub`, not `pub(crate)`: `lilyls`'s folding ranges need exactly this same "every block-shaped
/// construct" predicate — the formatter's breakable containers are exactly what folds — and
/// duplicating the `matches!` list in `lilyls` would let the two drift apart silently. Re-exported
/// as `lilyparse::fmt::is_breakable_container`.
#[must_use]
pub const fn is_breakable_container(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SequentialMusic
            | SyntaxKind::SimultaneousMusic
            | SyntaxKind::HeaderBlock
            | SyntaxKind::LayoutBlock
            | SyntaxKind::PaperBlock
            | SyntaxKind::MidiBlock
            | SyntaxKind::ScoreBlock
            | SyntaxKind::BookBlock
            | SyntaxKind::BookPartBlock
            | SyntaxKind::ContextDefBlock
            | SyntaxKind::WithBlock
            | SyntaxKind::MarkupList
            | SyntaxKind::MarkupScoreBlock
            | SyntaxKind::LyricMusic
            | SyntaxKind::ChordModeMusic
            | SyntaxKind::FigureModeMusic
            | SyntaxKind::DrumModeMusic
            | SyntaxKind::AlternativeExpr
    )
}

/// Whether `kind` opens a breakable container (`is_breakable_container`'s own delimiter).
#[must_use]
pub(crate) const fn is_open_delim(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::LBrace | SyntaxKind::LDoubleAngle)
}

/// Whether `kind` closes a breakable container.
#[must_use]
pub(crate) const fn is_close_delim(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::RBrace | SyntaxKind::RDoubleAngle)
}

/// Whether `kind` is rendered verbatim, never reformatted internally. See this module's own
/// documentation.
#[must_use]
pub(crate) const fn is_opaque(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::SchemeExpr)
}

/// A node's span, stable within one tree and cheap to hash — used instead of relying on
/// [`SyntaxNode`] identity, which this crate's red tree does not guarantee is stable across two
/// separately constructed views of the same position (see `crate::syntax::red`'s own
/// documentation on red nodes being rebuilt, not cached, on every walk).
pub(crate) type SpanKey = (u32, u32);

#[must_use]
pub(crate) fn span_key(node: &SyntaxNode) -> SpanKey {
    let range = node.text_range();
    (range.start().to_u32(), range.end().to_u32())
}

/// Every breakable container's broken-or-flat decision, computed once for a whole tree by
/// [`compute_decisions`].
#[derive(Debug, Default)]
pub(crate) struct Decisions {
    broken: FxHashMap<SpanKey, bool>,
}

impl Decisions {
    /// Whether `node` — which must be [`is_breakable_container`] — renders broken. `false` for
    /// any node this [`Decisions`] was never asked about (in particular, every non-container
    /// node), which is the correct default: a node this formatter never independently breaks.
    #[must_use]
    pub(crate) fn is_broken(&self, node: &SyntaxNode) -> bool {
        self.broken.get(&span_key(node)).copied().unwrap_or(false)
    }
}

/// [`compute_decisions_from`] starting at depth `0` — the whole-file case.
#[must_use]
pub(crate) fn compute_decisions(root: &SyntaxNode, opts: FormatOptions) -> Decisions {
    compute_decisions_from(root, 0, opts)
}

/// Compute every breakable container's broken-or-flat decision under `root`, per this module's
/// own documented rule: forced broken by an original newline between its own direct items, by a
/// line comment anywhere inside it, by a nested broken container, or by its flat width exceeding
/// `opts.max_width` at its estimated starting column; flat otherwise.
///
/// `start_depth` is `root`'s own nesting depth (its count of breakable-container ancestors,
/// itself excluded) — `0` for a whole file, or [`breakable_depth`] computed from `root`'s real
/// parent for `crate::fmt::format_range`'s single-subtree case, so the width estimate a range
/// reformat uses agrees with what a whole-file format would have computed for the same node.
#[must_use]
pub(crate) fn compute_decisions_from(
    root: &SyntaxNode,
    start_depth: usize,
    opts: FormatOptions,
) -> Decisions {
    let mut decisions = Decisions::default();
    visit(root, start_depth, opts, &mut decisions);
    decisions
}

/// Returns whether `node`'s own rendering (broken itself, or containing something broken) cannot
/// be embedded in a one-line rendering of its parent, and `node`'s own flat-rendered width.
fn visit(
    node: &SyntaxNode,
    depth: usize,
    opts: FormatOptions,
    decisions: &mut Decisions,
) -> (bool, usize) {
    if is_opaque(node.kind()) {
        let text = node.text();
        return (text.contains('\n'), text.chars().count());
    }

    let is_container = is_breakable_container(node.kind());
    let child_depth = if is_container { depth + 1 } else { depth };

    let mut any_descendant_unbreakable = false;
    let mut has_line_comment = false;
    let mut has_newline_in_own_whitespace = false;
    let mut flat_width = 0usize;

    for child in node.children_with_tokens() {
        match child {
            SyntaxElement::Node(child_node) => {
                let (child_unbreakable, width) = visit(&child_node, child_depth, opts, decisions);
                any_descendant_unbreakable |= child_unbreakable;
                flat_width += width;
            }
            SyntaxElement::Token(token) => match token.kind() {
                SyntaxKind::Whitespace => {
                    if token.text().contains('\n') {
                        has_newline_in_own_whitespace = true;
                    }
                    flat_width += 1; // one canonical space, in the node's own flat rendering
                }
                SyntaxKind::LineComment => {
                    has_line_comment = true;
                    flat_width += token.text().chars().count();
                }
                _ => flat_width += token.text().chars().count(),
            },
        }
    }

    if !is_container {
        // A generic node never independently decides to break (this module's own scope), so a
        // raw newline in *its own* whitespace does not propagate — only a line comment, or an
        // already-broken descendant container, forces its ancestors.
        return (any_descendant_unbreakable || has_line_comment, flat_width);
    }

    let column_budget = depth.saturating_mul(usize::try_from(opts.indent_width).unwrap_or(2));
    let width_exceeded =
        column_budget + flat_width > usize::try_from(opts.max_width).unwrap_or(100);
    let broken = has_newline_in_own_whitespace
        || has_line_comment
        || any_descendant_unbreakable
        || width_exceeded;

    decisions.broken.insert(span_key(node), broken);
    (broken, flat_width)
}

/// This node's estimated nesting depth — the count of [`is_breakable_container`] ancestors,
/// `node` included if it is one itself. Used by `crate::fmt::format` to seed rendering at the
/// right indent when starting from an arbitrary node (`crate::fmt::format_range`), matching the
/// depth [`compute_decisions`]'s own width estimate would have assigned it.
#[must_use]
pub(crate) fn breakable_depth(node: &SyntaxNode) -> usize {
    let mut depth = 0;
    let mut current = Some(node.clone());
    while let Some(n) = current {
        if is_breakable_container(n.kind()) {
            depth += 1;
        }
        current = n.parent();
    }
    depth
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    fn root(source: &str) -> SyntaxNode {
        let text = Text::from_str(source).expect("valid text");
        parse(&text).syntax()
    }

    fn only_sequential_music(root: &SyntaxNode) -> SyntaxNode {
        root.descendants()
            .find(|n| n.kind() == SyntaxKind::SequentialMusic)
            .expect("a SequentialMusic node")
    }

    #[test]
    fn a_short_flat_block_stays_flat() {
        let tree = root("{ c4 d4 e4 }");
        let decisions = compute_decisions(&tree, FormatOptions::default());
        assert!(!decisions.is_broken(&only_sequential_music(&tree)));
    }

    #[test]
    fn a_block_already_split_across_lines_is_forced_broken() {
        let tree = root("{ c4\n  d4 }");
        let decisions = compute_decisions(&tree, FormatOptions::default());
        assert!(decisions.is_broken(&only_sequential_music(&tree)));
    }

    #[test]
    fn an_over_width_flat_block_is_forced_broken() {
        let long = "c4 ".repeat(50);
        let source = format!("{{ {long}}}");
        let tree = root(&source);
        let opts = FormatOptions {
            max_width: 20,
            ..FormatOptions::default()
        };
        let decisions = compute_decisions(&tree, opts);
        assert!(decisions.is_broken(&only_sequential_music(&tree)));
    }

    #[test]
    fn a_line_comment_forces_its_container_broken() {
        let tree = root("{ c4 % a comment\n d4 }");
        let decisions = compute_decisions(&tree, FormatOptions::default());
        assert!(decisions.is_broken(&only_sequential_music(&tree)));
    }

    #[test]
    fn a_broken_nested_container_forces_its_ancestor_broken() {
        let tree = root("{ \\new Staff { c4\n d4 } }");
        let decisions = compute_decisions(&tree, FormatOptions::default());
        let outer = tree
            .descendants()
            .find(|n| n.kind() == SyntaxKind::SequentialMusic)
            .expect("the outer SequentialMusic");
        assert!(decisions.is_broken(&outer));
    }

    #[test]
    fn a_block_comment_alone_does_not_force_a_break() {
        let tree = root("{ c4 %{ inline %} d4 }");
        let decisions = compute_decisions(&tree, FormatOptions::default());
        assert!(!decisions.is_broken(&only_sequential_music(&tree)));
    }

    #[test]
    fn breakable_depth_counts_only_breakable_ancestors() {
        let tree = root("{ \\new Staff { c4 } }");
        let inner = tree
            .descendants()
            .filter(|n| n.kind() == SyntaxKind::SequentialMusic)
            .nth(1)
            .expect("the inner SequentialMusic");
        assert_eq!(breakable_depth(&inner), 2);
    }
}
