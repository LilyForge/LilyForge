// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`render_file`] and [`render_range`]: the actual string-building renderer, driven by
//! [`super::style`]'s pure broken/flat decisions.
//!
//! # The one rewrite rule
//!
//! Every [`crate::syntax::SyntaxKind::Whitespace`] token this renderer encounters is rewritten
//! according to exactly three cases, checked in this order: (1) the immediately preceding element
//! was a [`crate::syntax::SyntaxKind::LineComment`] — always at least one real newline, regardless
//! of anything else, because a line comment already consumed to end of line and cannot be
//! followed by anything but one; (2) it sits between two direct items of a broken breakable
//! container, or between a broken container's last item and its closing delimiter, or between two
//! top-level constructs — a newline (capped at two, preserving at most one blank line) plus the
//! target depth's indent; (3) anything else — a single canonical space. Every other token's text
//! is copied verbatim; no token is ever inserted or deleted. See the crate rustdoc's own *Never
//! changes meaning* section for what this buys.

use lilycore::span::TextRange;
use lilycore::text::{TextEdit, TextEdits};

use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

use super::style::{self, Decisions};
use super::FormatOptions;

/// Render the whole file rooted at `root`.
#[must_use]
pub(super) fn render_file(root: &SyntaxNode, opts: FormatOptions) -> String {
    let decisions = style::compute_decisions(root, opts);
    let mut renderer = Renderer::new(opts, &decisions);
    renderer.render_top_level(root);
    renderer.finish()
}

/// Render only the smallest enclosing renderable unit containing `range`, as a single-edit
/// [`TextEdits`] replacing that unit's own span.
#[must_use]
pub(super) fn render_range(root: &SyntaxNode, range: TextRange, opts: FormatOptions) -> TextEdits {
    let Some(target) = smallest_enclosing_unit(root, range) else {
        return TextEdits::empty();
    };

    // Decisions are purely bottom-up (an ancestor's broken-or-flat choice never depends on
    // anything outside its own subtree — see `super::style`'s own documentation), so it is
    // correct, and cheaper than reformatting the whole file, to compute them rooted at `target`
    // alone, seeded with `target`'s real starting depth.
    let start_depth = ancestor_breakable_depth(&target);
    let decisions = style::compute_decisions_from(&target, start_depth, opts);
    let mut renderer = Renderer::new(opts, &decisions);
    renderer.render_node(&target, start_depth);
    let new_text = renderer.finish_unterminated();

    TextEdits::single(TextEdit::new(target.text_range(), new_text))
}

/// `node`'s own starting depth: its parent's [`style::breakable_depth`], or `0` at the root —
/// [`render_range`]'s seed for [`style::compute_decisions_from`], deliberately excluding `node`
/// itself (which, if it is a container, adds its own level internally when rendering its items).
fn ancestor_breakable_depth(node: &SyntaxNode) -> usize {
    node.parent()
        .map_or(0, |parent| style::breakable_depth(&parent))
}

/// The nearest ancestor of the deepest node containing `range` that is either a breakable
/// container or a direct top-level child of the source file.
fn smallest_enclosing_unit(root: &SyntaxNode, range: TextRange) -> Option<SyntaxNode> {
    let mut innermost: Option<SyntaxNode> = None;
    for node in root.descendants() {
        if node.text_range().contains_range(range) {
            // Pre-order visits a parent before its children, and a child's range is always a
            // subset of a containing parent's, so the last match seen is the deepest one.
            innermost = Some(node);
        }
    }
    let mut current = innermost?;
    loop {
        if style::is_breakable_container(current.kind()) {
            return Some(current);
        }
        let Some(parent) = current.parent() else {
            return Some(current);
        };
        if parent.kind() == SyntaxKind::SourceFile {
            return Some(current);
        }
        current = parent;
    }
}

/// The mutable state one [`render_file`]/[`render_range`] call threads through its recursion.
struct Renderer<'a> {
    out: String,
    opts: FormatOptions,
    decisions: &'a Decisions,
    prev_was_line_comment: bool,
}

impl<'a> Renderer<'a> {
    fn new(opts: FormatOptions, decisions: &'a Decisions) -> Self {
        Self {
            out: String::new(),
            opts,
            decisions,
            prev_was_line_comment: false,
        }
    }

    /// [`Renderer::out`], with leading blank lines dropped and exactly one trailing newline —
    /// the canonical whole-file convention.
    fn finish(mut self) -> String {
        let trimmed = self.out.trim_end().len();
        self.out.truncate(trimmed);
        if !self.out.is_empty() {
            self.out.push('\n');
        }
        self.out
    }

    /// [`Renderer::out`] as-is, with no trailing-newline convention applied — for
    /// [`render_range`], whose replacement text must match exactly the span it replaces, with
    /// neither a newline invented nor one removed.
    fn finish_unterminated(self) -> String {
        self.out
    }

    fn indent_unit(&self) -> usize {
        usize::try_from(self.opts.indent_width).unwrap_or(2)
    }

    fn emit_newlines_and_indent(&mut self, count: usize, depth: usize) {
        for _ in 0..count {
            self.out.push('\n');
        }
        for _ in 0..(self.indent_unit() * depth) {
            self.out.push(' ');
        }
    }

    /// Every top-level construct on its own line (always "broken": there is no flat form for the
    /// whole file), with at most one blank line preserved between two of them, leading blank
    /// lines dropped and trailing whitespace left to [`Renderer::finish`].
    fn render_top_level(&mut self, root: &SyntaxNode) {
        let mut started = false;
        let mut children = root.children_with_tokens().peekable();
        while let Some(element) = children.next() {
            if let SyntaxElement::Token(token) = &element {
                if token.kind() == SyntaxKind::Whitespace {
                    let force = self.prev_was_line_comment;
                    self.prev_was_line_comment = false;
                    if !started || children.peek().is_none() {
                        // Leading or trailing: dropped entirely; `finish` adds the one
                        // canonical trailing newline.
                        continue;
                    }
                    let count = if force {
                        capped_newlines(token.text()).max(1)
                    } else {
                        capped_newlines(token.text())
                    };
                    self.emit_newlines_and_indent(count.max(1), 0);
                    continue;
                }
            }
            started = true;
            self.prev_was_line_comment =
                matches!(&element, SyntaxElement::Token(t) if t.kind() == SyntaxKind::LineComment);
            self.render_element(&element, 0);
        }
    }

    fn render_element(&mut self, element: &SyntaxElement, depth: usize) {
        match element {
            SyntaxElement::Node(node) => self.render_node(node, depth),
            SyntaxElement::Token(token) => self.out.push_str(token.text()),
        }
    }

    /// Render `node`, whose own rendering starts at indent `depth` (its *items*, if it is a
    /// broken breakable container, are one level deeper — see [`super::style`]).
    fn render_node(&mut self, node: &SyntaxNode, depth: usize) {
        if style::is_opaque(node.kind()) {
            self.out.push_str(&node.text());
            self.prev_was_line_comment = false;
            return;
        }

        let is_container = style::is_breakable_container(node.kind());
        let broken = is_container && self.decisions.is_broken(node);
        let item_depth = depth + 1;

        let mut seen_open = false;
        let mut children = node.children_with_tokens().peekable();
        while let Some(element) = children.next() {
            if let SyntaxElement::Token(token) = &element {
                if token.kind() == SyntaxKind::Whitespace {
                    let in_items_area = is_container && seen_open;
                    let next_kind = children.peek().map(SyntaxElement::kind);
                    let next_is_close = next_kind.is_some_and(style::is_close_delim);
                    let next_is_comment = next_kind.is_some_and(is_comment);
                    let target_depth = if in_items_area && !next_is_close {
                        item_depth
                    } else {
                        depth
                    };
                    self.render_whitespace(
                        token.text(),
                        in_items_area,
                        broken,
                        next_is_comment,
                        target_depth,
                    );
                    self.prev_was_line_comment = false;
                    continue;
                }
            }

            let child_depth = if is_container && seen_open {
                item_depth
            } else {
                depth
            };
            self.render_element(&element, child_depth);

            if let SyntaxElement::Token(token) = &element {
                if is_container && style::is_open_delim(token.kind()) {
                    seen_open = true;
                }
            }
            self.prev_was_line_comment =
                matches!(&element, SyntaxElement::Token(t) if t.kind() == SyntaxKind::LineComment);
        }
    }

    /// Rewrite one whitespace token, per the crate rustdoc's *one rewrite rule*, in the priority
    /// order it states: (1) right after a line comment, (2) right before a comment of either kind
    /// — preserved as originally written, independent of `broken`, so a same-line trailing
    /// comment stays attached to what precedes it while a comment the author already put on its
    /// own line keeps that break, (3) an ordinary item separator inside a container, governed by
    /// `broken`, or (4) anywhere else, a single space. `target_depth` is already resolved by the
    /// caller (item depth, or the container's own depth right before its closing delimiter).
    fn render_whitespace(
        &mut self,
        original: &str,
        in_items_area: bool,
        broken: bool,
        next_is_comment: bool,
        target_depth: usize,
    ) {
        if self.prev_was_line_comment {
            self.emit_newlines_and_indent(capped_newlines(original), target_depth);
            return;
        }
        if next_is_comment {
            if original.contains('\n') {
                self.emit_newlines_and_indent(capped_newlines(original), target_depth);
            } else {
                self.out.push(' ');
            }
            return;
        }
        if in_items_area && broken {
            self.emit_newlines_and_indent(capped_newlines(original), target_depth);
        } else {
            self.out.push(' ');
        }
    }
}

/// Whether `kind` is either comment kind — a same-line trailing one stays attached to what
/// precedes it, per [`Renderer::render_whitespace`]'s own documentation.
fn is_comment(kind: SyntaxKind) -> bool {
    matches!(kind, SyntaxKind::LineComment | SyntaxKind::BlockComment)
}

/// The original whitespace's newline count, clamped to at most two (at most one blank line
/// survives) and at least one (a caller only calls this once it has already decided a newline
/// belongs here at all).
fn capped_newlines(text: &str) -> usize {
    text.matches('\n').count().clamp(1, 2)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    #[test]
    fn capped_newlines_is_bounded_both_ways() {
        assert_eq!(super::capped_newlines(" "), 1);
        assert_eq!(super::capped_newlines("\n"), 1);
        assert_eq!(super::capped_newlines("\n\n"), 2);
        assert_eq!(super::capped_newlines("\n\n\n\n"), 2);
    }
}
