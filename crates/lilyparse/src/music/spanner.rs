// SPDX-License-Identifier: MIT OR Apache-2.0

//! Whole-compilation-unit spanner pairing.
//!
//! The parser defers this deliberately: `ast::SpannerToken` reports each slur/phrasing-slur/
//! beam/tie mark individually, "never assumed paired", because a single parse has no reach beyond
//! one tree. This module has that reach — it walks a whole file's tree in source order and pairs
//! what can be paired, representing what cannot (a stray `)`, an unterminated `(`) as data rather
//! than as an error, per this crate's standing boundary between a semantic *fact* and a
//! `Diagnostic` ([`crate::diagnostics`] assigns the latter).
//!
//! # Scope
//!
//! Pairing is **per file**, not per compilation unit in this first pass: a slur that opens in one
//! `\include`d file and closes in another is not a shape the corpus exercises, and reaching across
//! files needs the same file-ordering `crate::music::pitch::LanguageTimeline` documents needing
//! from `crate::db::Snapshot::compilation_unit_closure` — left to the caller that has it, rather
//! than guessed at here.

use lilycore::span::TextRange;

use crate::ast::{AstNode, AstToken, Chord, Note, SpannerEdge, SpannerKind, SpannerToken};
use crate::syntax::{SyntaxElement, SyntaxNode};

/// One slur/phrasing-slur/beam's pairing outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpannerMatch {
    /// An opening mark paired with its closing mark.
    Paired {
        /// The opening mark's range.
        open: TextRange,
        /// The closing mark's range.
        close: TextRange,
    },
    /// An opening mark with no closing mark found anywhere later in the file.
    UnmatchedOpen(TextRange),
    /// A closing mark with no opening mark found anywhere earlier in the file.
    UnmatchedClose(TextRange),
}

/// One tie's pairing outcome: a tie mark connects to the next note-like event after it, if one
/// exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TieMatch {
    /// The tie mark's range.
    pub tie: TextRange,
    /// The next note-like event's range, if the tie is not the last thing in the file.
    pub next_note: Option<TextRange>,
}

/// Every spanner in one file, paired where a pair exists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpannerPairing {
    /// Every slur (`(` … `)`), paired or not.
    pub slurs: Vec<SpannerMatch>,
    /// Every phrasing slur (`\(` … `\)`), paired or not.
    pub phrasing_slurs: Vec<SpannerMatch>,
    /// Every beam (`[` … `]`), paired or not.
    pub beams: Vec<SpannerMatch>,
    /// Every tie (`~`), matched to the note-like event following it.
    pub ties: Vec<TieMatch>,
}

impl SpannerPairing {
    /// Walk `root`'s whole tree in source order and pair every spanner it contains.
    #[must_use]
    pub fn compute(root: &SyntaxNode) -> Self {
        let mut slur_stack = Vec::new();
        let mut phrasing_stack = Vec::new();
        let mut beam_stack = Vec::new();
        let mut pending_ties: Vec<TextRange> = Vec::new();

        let mut pairing = Self::default();

        for element in ordered_elements(root) {
            match element {
                SyntaxElement::Token(token) => {
                    let Some(spanner) = SpannerToken::cast(token) else {
                        continue;
                    };
                    let range = spanner.syntax().text_range();
                    match spanner.kind() {
                        SpannerKind::Slur => {
                            resolve_edge(&mut slur_stack, &mut pairing.slurs, &spanner, range);
                        }
                        SpannerKind::PhrasingSlur => {
                            resolve_edge(
                                &mut phrasing_stack,
                                &mut pairing.phrasing_slurs,
                                &spanner,
                                range,
                            );
                        }
                        SpannerKind::Beam => {
                            resolve_edge(&mut beam_stack, &mut pairing.beams, &spanner, range);
                        }
                        SpannerKind::Tie => pending_ties.push(range),
                    }
                }
                SyntaxElement::Node(node) => {
                    if !pending_ties.is_empty() && is_note_like(&node) {
                        let note_range = node.text_range();
                        for tie in pending_ties.drain(..) {
                            pairing.ties.push(TieMatch {
                                tie,
                                next_note: Some(note_range),
                            });
                        }
                    }
                }
            }
        }

        for open in slur_stack {
            pairing.slurs.push(SpannerMatch::UnmatchedOpen(open));
        }
        for open in phrasing_stack {
            pairing
                .phrasing_slurs
                .push(SpannerMatch::UnmatchedOpen(open));
        }
        for open in beam_stack {
            pairing.beams.push(SpannerMatch::UnmatchedOpen(open));
        }
        for tie in pending_ties {
            pairing.ties.push(TieMatch {
                tie,
                next_note: None,
            });
        }

        pairing
    }
}

fn resolve_edge(
    stack: &mut Vec<TextRange>,
    matches: &mut Vec<SpannerMatch>,
    spanner: &SpannerToken,
    range: TextRange,
) {
    match spanner.edge() {
        Some(SpannerEdge::Open) => stack.push(range),
        Some(SpannerEdge::Close) => {
            if let Some(open) = stack.pop() {
                matches.push(SpannerMatch::Paired { open, close: range });
            } else {
                matches.push(SpannerMatch::UnmatchedClose(range));
            }
        }
        None => {}
    }
}

fn is_note_like(node: &SyntaxNode) -> bool {
    Note::cast(node.clone()).is_some() || Chord::cast(node.clone()).is_some()
}

/// Every element of `root`'s subtree (itself included), in source order — an explicit-stack
/// depth-first pre-order walk, never recursive, matching [`SyntaxNode::descendants`]'s own
/// rationale: a deeply nested score must not risk the call stack.
fn ordered_elements(root: &SyntaxNode) -> Vec<SyntaxElement> {
    let mut ordered = Vec::new();
    let mut stack: Vec<SyntaxElement> = vec![SyntaxElement::Node(root.clone())];
    // Standard iterative pre-order: record the popped element, then push its children in reverse
    // so the first child is the next one popped.
    while let Some(element) = stack.pop() {
        if let SyntaxElement::Node(node) = &element {
            let mut children: Vec<SyntaxElement> = node.children_with_tokens().collect();
            children.reverse();
            stack.extend(children);
        }
        ordered.push(element);
    }
    ordered
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    fn pairing_for(source: &str) -> SpannerPairing {
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        SpannerPairing::compute(&parse_result.syntax())
    }

    #[test]
    fn a_well_formed_slur_pairs() {
        let pairing = pairing_for("{ c4( d4) }");
        assert_eq!(pairing.slurs.len(), 1);
        assert!(matches!(pairing.slurs[0], SpannerMatch::Paired { .. }));
    }

    #[test]
    fn an_unterminated_slur_is_reported_as_unmatched_data_not_an_error() {
        let pairing = pairing_for("{ c4( d4 }");
        assert_eq!(pairing.slurs.len(), 1);
        assert!(matches!(pairing.slurs[0], SpannerMatch::UnmatchedOpen(_)));
    }

    #[test]
    fn a_stray_close_with_no_opening_is_reported() {
        let pairing = pairing_for("{ c4) d4 }");
        assert_eq!(pairing.slurs.len(), 1);
        assert!(matches!(pairing.slurs[0], SpannerMatch::UnmatchedClose(_)));
    }

    #[test]
    fn nested_slur_kinds_do_not_interfere_with_each_other() {
        let pairing = pairing_for("{ c4([ d4]) }");
        assert_eq!(pairing.slurs.len(), 1);
        assert_eq!(pairing.beams.len(), 1);
        assert!(matches!(pairing.slurs[0], SpannerMatch::Paired { .. }));
        assert!(matches!(pairing.beams[0], SpannerMatch::Paired { .. }));
    }

    #[test]
    fn a_tie_matches_the_following_note() {
        let pairing = pairing_for("{ c4~ c4 }");
        assert_eq!(pairing.ties.len(), 1);
        assert!(pairing.ties[0].next_note.is_some());
    }

    #[test]
    fn a_trailing_tie_with_nothing_after_it_is_unmatched() {
        let pairing = pairing_for("{ c4~ }");
        assert_eq!(pairing.ties.len(), 1);
        assert_eq!(pairing.ties[0].next_note, None);
    }
}
