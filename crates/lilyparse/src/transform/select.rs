// SPDX-License-Identifier: MIT OR Apache-2.0

//! Reading a selection as music: which whole items it covers, and which construct a cursor is in.

use lilycore::span::{TextRange, TextSize};

use super::{refusal, Location, Refusal, RefusalKind};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

/// Contiguous whole items of one music sequence.
#[derive(Debug, Clone)]
pub(crate) struct Items {
    /// The `{ … }` or `<< … >>` they belong to, or `None` when the selection is one whole node
    /// that is not inside a sequence (an assignment's value).
    pub(crate) parent: Option<SyntaxNode>,
    /// The music nodes covered, in order.
    pub(crate) nodes: Vec<SyntaxNode>,
    /// From the first item's start to the last one's end, trailing postfix events included.
    pub(crate) range: TextRange,
}

/// `range` without leading and trailing ASCII whitespace.
pub(crate) fn trimmed(text: &str, range: TextRange) -> TextRange {
    let slice = text
        .get(range.start().to_usize()..range.end().to_usize())
        .unwrap_or("");
    let leading = slice.len() - slice.trim_start().len();
    let trailing = slice.len() - slice.trim_end().len();
    if leading == slice.len() {
        return TextRange::empty(range.start());
    }
    let start = range.start().saturating_add(size(leading));
    let end = range.end().saturating_sub(size(trailing));
    TextRange::new(start, end).unwrap_or(range)
}

pub(crate) fn size(value: usize) -> TextSize {
    TextSize::from_usize(value).unwrap_or(TextSize::MAX)
}

/// The smallest node whose range contains `range`.
pub(crate) fn covering(root: &SyntaxNode, range: TextRange) -> SyntaxNode {
    let mut current = root.clone();
    loop {
        let next = current.children().find(|child| {
            child.text_range().contains_range(range)
                && !(range.is_empty()
                    && child.text_range().end() == range.start()
                    && child.text_range().start() != range.start())
        });
        match next {
            Some(child) => current = child,
            None => return current,
        }
    }
}

/// The innermost ancestor-or-self of the node covering `range` that satisfies `predicate`.
pub(crate) fn enclosing(
    root: &SyntaxNode,
    range: TextRange,
    predicate: impl Fn(&SyntaxNode) -> bool,
) -> Option<SyntaxNode> {
    let mut current = Some(covering(root, range));
    while let Some(node) = current {
        if predicate(&node) {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

/// Every `Word` token under `root`, in source order.
pub(crate) fn word_tokens(root: &SyntaxNode) -> Vec<crate::syntax::SyntaxToken> {
    root.descendants()
        .flat_map(|node| {
            node.children_with_tokens()
                .filter_map(|element| element.as_token().cloned())
                .filter(|token| token.kind() == SyntaxKind::Word)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The command name of a `MusicFunctionCall`-shaped node, without its backslash.
pub(crate) fn command_name(node: &SyntaxNode) -> String {
    node.first_token()
        .map(|token| token.text().trim_start_matches('\\').to_owned())
        .unwrap_or_default()
}

/// Whether a node is in lyric, chord, drum or figure mode, or in a `\header`/`\layout`/`\paper`.
pub(crate) fn outside_ordinary_music(node: &SyntaxNode) -> bool {
    let mut current = Some(node.clone());
    while let Some(ancestor) = current {
        if matches!(
            ancestor.kind(),
            SyntaxKind::LyricMusic
                | SyntaxKind::ChordModeMusic
                | SyntaxKind::DrumModeMusic
                | SyntaxKind::FigureModeMusic
                | SyntaxKind::HeaderBlock
                | SyntaxKind::LayoutBlock
                | SyntaxKind::PaperBlock
                | SyntaxKind::MidiBlock
                | SyntaxKind::MarkupExpr
                | SyntaxKind::SchemeExpr
        ) {
            return true;
        }
        current = ancestor.parent();
    }
    false
}

fn is_sequence(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SequentialMusic | SyntaxKind::SimultaneousMusic
    )
}

/// Whether `element` decorates the item before it when written right after it: `-.`, `~`, `(`,
/// `\p`, `^"text"`.
fn is_postfix(element: &SyntaxElement) -> bool {
    match element {
        SyntaxElement::Node(node) => matches!(
            node.kind(),
            SyntaxKind::ScriptEvent | SyntaxKind::MusicFunctionCall
        ),
        SyntaxElement::Token(token) => {
            token.kind() == SyntaxKind::Punct && matches!(token.text(), "~" | "(" | ")" | "[" | "]")
                || token.kind() == SyntaxKind::CommandWord && matches!(token.text(), "\\(" | "\\)")
        }
    }
}

/// The whole items `selection` covers.
///
/// # Errors
///
/// When the selection is empty, cuts through an item, or is not inside music.
#[allow(clippy::too_many_lines)] // Find the sequence, then the covered elements: one reading of the selection.
pub(crate) fn items(
    root: &SyntaxNode,
    text: &str,
    doc: usize,
    selection: TextRange,
) -> Result<Items, Refusal> {
    let range = trimmed(text, selection);
    let location = Some(Location {
        document: doc,
        range: range.into(),
    });
    if range.is_empty() {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "empty-selection",
            "select the music to transform",
            location,
        ));
    }
    let node = covering(root, range);
    if outside_ordinary_music(&node) {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-music",
            "the selection is not in ordinary music: lyric, chord, drum and figure mode, markup and Scheme are not transformed",
            location,
        ));
    }
    // The innermost sequence whose interior — between its brackets — holds the selection.
    let mut parent = Some(node.clone());
    while let Some(candidate) = parent.clone() {
        if is_sequence(candidate.kind()) {
            let interior_start = candidate
                .first_token()
                .map(|token| token.text_range().end());
            let interior_end = candidate
                .last_token()
                .map(|token| token.text_range().start());
            if let (Some(start), Some(end)) = (interior_start, interior_end) {
                if range.start() >= start && range.end() <= end {
                    break;
                }
            }
        }
        parent = candidate.parent();
    }
    let Some(parent) = parent else {
        let whole = node.text_range() == range && node.kind() != SyntaxKind::SourceFile;
        if whole {
            return Ok(Items {
                parent: None,
                nodes: vec![node.clone()],
                range,
            });
        }
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-whole-items",
            "the selection does not cover whole musical items",
            location,
        ));
    };

    let elements: Vec<SyntaxElement> = parent.children_with_tokens().collect();
    let mut first = None;
    let mut last = None;
    for (index, element) in elements.iter().enumerate() {
        if matches!(
            element.kind(),
            SyntaxKind::Whitespace | SyntaxKind::LineComment | SyntaxKind::BlockComment
        ) {
            continue;
        }
        let element_range = element.text_range();
        if !element_range.intersects(range)
            || element_range.end() == range.start()
            || element_range.start() == range.end()
        {
            continue;
        }
        if !range.contains_range(element_range) {
            return Err(refusal(
                RefusalKind::UnsupportedSyntax,
                "not-whole-items",
                "the selection cuts through a note, chord or command; select whole items",
                Some(Location {
                    document: doc,
                    range: element_range.into(),
                }),
            ));
        }
        if first.is_none() {
            first = Some(index);
        }
        last = Some(index);
    }
    let (Some(first), Some(mut last)) = (first, last) else {
        return Err(refusal(
            RefusalKind::UnsupportedSyntax,
            "not-whole-items",
            "the selection holds no music",
            location,
        ));
    };
    // Postfix events written right after the last item belong to it.
    while let Some(next) = elements.get(last + 1) {
        let adjacent = next.text_range().start() == elements[last].text_range().end();
        if adjacent && is_postfix(next) {
            last += 1;
        } else {
            break;
        }
    }
    let nodes: Vec<SyntaxNode> = elements[first..=last]
        .iter()
        .filter_map(|element| element.as_node().cloned())
        .collect();
    let start = elements[first].text_range().start();
    let end = elements[last].text_range().end();
    Ok(Items {
        parent: Some(parent),
        nodes,
        range: TextRange::new(start, end).unwrap_or(range),
    })
}
