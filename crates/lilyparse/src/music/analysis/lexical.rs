// SPDX-License-Identifier: MIT OR Apache-2.0

//! The lexical pass: what LilyPond's parser tracks in *source* order rather than in the music
//! tree — the default duration, the note-name language, and which definition of a name is the
//! latest at any point — walked through `\include`d text exactly where it is included.

use std::collections::{BTreeMap, BTreeSet};

use lilycore::span::{TextRange, TextSize};

use super::{
    AnalysisInput, Definition, DocIndex, DurationFact, MusicAnalysis, NodeKey, OpaqueConstruct,
    OpaqueReason, RootKey, Visit, VisitId, WrittenDuration,
};
use crate::ast::{AstNode, Duration as DurationNode, LanguageDirective};
use crate::music::duration::{log_for_named, log_for_numeric};
use crate::music::{Rational, DEFAULT_LANGUAGE};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode};

/// Include nesting the analysis follows before reporting [`OpaqueReason::Limit`].
const MAX_INCLUDE_DEPTH: usize = 32;

/// A root waiting for evaluation.
#[derive(Debug, Clone)]
pub(super) struct LexRoot {
    pub(super) visit: VisitId,
    pub(super) node: SyntaxNode,
    pub(super) key: RootKey,
}

/// What the lexical pass hands to evaluation.
#[derive(Debug, Default)]
pub(super) struct Lexical {
    /// The lexical order of every node a name could be looked up from, and of every definition.
    pub(super) orders: BTreeMap<NodeKey, u64>,
    /// The language in force at every pitch word.
    pub(super) languages: BTreeMap<NodeKey, String>,
    /// Roots, in lexical order.
    pub(super) roots: Vec<LexRoot>,
}

struct Walker<'a, 'b> {
    input: AnalysisInput<'a>,
    analysis: &'b mut MusicAnalysis,
    lexical: Lexical,
    language: String,
    duration: WrittenDuration,
    order: u64,
    referenced: BTreeSet<String>,
    include_stack: Vec<DocIndex>,
    music_ordinals: BTreeMap<DocIndex, usize>,
    definition_occurrences: BTreeMap<String, usize>,
}

pub(super) fn walk(input: AnalysisInput<'_>, analysis: &mut MusicAnalysis) -> Lexical {
    let referenced = referenced_names(input);
    let mut walker = Walker {
        input,
        analysis,
        lexical: Lexical::default(),
        language: DEFAULT_LANGUAGE.to_owned(),
        duration: WrittenDuration::quarter(),
        order: 0,
        referenced,
        include_stack: Vec::new(),
        music_ordinals: BTreeMap::new(),
        definition_occurrences: BTreeMap::new(),
    };
    if input.entry < input.documents.len() {
        walker.visit_document(input.entry, None);
    }
    walker.finish()
}

/// Every name written as `\name` anywhere in the unit.
fn referenced_names(input: AnalysisInput<'_>) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for document in input.documents {
        for node in document.root.descendants() {
            for element in node.children_with_tokens() {
                if let SyntaxElement::Token(token) = element {
                    if token.kind() == SyntaxKind::CommandWord {
                        names.insert(token.text().trim_start_matches('\\').to_owned());
                    }
                }
            }
        }
    }
    names
}

impl Walker<'_, '_> {
    fn finish(mut self) -> Lexical {
        // A root definition is one nothing refers to; which those are is only known once every
        // definition has been seen.
        let roots = std::mem::take(&mut self.lexical.roots);
        self.lexical.roots = roots
            .into_iter()
            .filter(|root| match &root.key {
                RootKey::Music { .. } => true,
                RootKey::Definition { name, .. } => !self.referenced.contains(name),
            })
            .collect();
        self.lexical
    }

    fn next_order(&mut self) -> u64 {
        self.order += 1;
        self.order
    }

    fn visit_document(&mut self, doc: DocIndex, included_from: Option<(VisitId, TextSize)>) {
        let visit = self.analysis.visits.len();
        self.analysis.visits.push(Visit { doc, included_from });
        self.include_stack.push(doc);
        let root = self.input.documents[doc].root.clone();
        for element in root.children_with_tokens() {
            let SyntaxElement::Node(node) = element else {
                continue;
            };
            self.top_level_item(visit, doc, &node);
        }
        self.include_stack.pop();
    }

    fn top_level_item(&mut self, visit: VisitId, doc: DocIndex, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::IncludeStmt => self.include(visit, doc, node),
            SyntaxKind::LanguageStmt => self.language_directive(node),
            SyntaxKind::Version
            | SyntaxKind::HeaderBlock
            | SyntaxKind::PaperBlock
            | SyntaxKind::LayoutBlock
            | SyntaxKind::MidiBlock
            | SyntaxKind::SchemeExpr
            | SyntaxKind::MarkupExpr
            | SyntaxKind::MarkupList => self.walk_node(visit, node),
            SyntaxKind::Assignment => self.assignment(visit, doc, node),
            _ => {
                let ordinal = self.music_ordinals.entry(doc).or_insert(0);
                let key = RootKey::Music {
                    doc,
                    ordinal: *ordinal,
                };
                *ordinal += 1;
                let order = self.next_order();
                self.lexical.orders.insert(
                    NodeKey {
                        visit,
                        offset: node.text_range().start(),
                    },
                    order,
                );
                self.lexical.roots.push(LexRoot {
                    visit,
                    node: node.clone(),
                    key,
                });
                self.walk_node(visit, node);
            }
        }
    }

    fn include(&mut self, visit: VisitId, doc: DocIndex, node: &SyntaxNode) {
        let offset = node.text_range().start();
        let Some(&target) = self.input.documents[doc].includes.get(&offset) else {
            return;
        };
        if target >= self.input.documents.len() {
            return;
        }
        if self.include_stack.contains(&target) {
            self.opaque(doc, visit, node.text_range(), OpaqueReason::IncludeCycle);
            return;
        }
        if self.include_stack.len() >= MAX_INCLUDE_DEPTH {
            self.opaque(doc, visit, node.text_range(), OpaqueReason::Limit);
            return;
        }
        self.visit_document(target, Some((visit, offset)));
    }

    fn language_directive(&mut self, node: &SyntaxNode) {
        if let Some(language) = LanguageDirective::cast(node.clone())
            .and_then(|directive| directive.language())
            .map(|literal| literal.value())
        {
            self.language = language;
        }
    }

    fn assignment(&mut self, visit: VisitId, doc: DocIndex, node: &SyntaxNode) {
        let assignment = crate::ast::Assignment::cast(node.clone());
        let name = assignment
            .as_ref()
            .and_then(crate::ast::Assignment::name)
            .map(|token| token.text().to_owned());
        let value = assignment
            .as_ref()
            .and_then(crate::ast::Assignment::value)
            .and_then(|element| element.as_node().cloned());
        // The value is walked first: a reference inside it (`mel = { \mel \mel }`) means the
        // definition *before* this one, which is what LilyPond evaluates it against.
        self.walk_node(visit, node);
        let order = self.next_order();
        if let Some(name) = name {
            let occurrence = self.definition_occurrences.entry(name.clone()).or_insert(0);
            let key = RootKey::Definition {
                name: name.clone(),
                occurrence: *occurrence,
            };
            *occurrence += 1;
            if let Some(value) = &value {
                if is_music_value(value) {
                    self.lexical.roots.push(LexRoot {
                        visit,
                        node: value.clone(),
                        key,
                    });
                }
            }
            self.analysis.definitions.push(Definition {
                referenced: self.referenced.contains(&name),
                name,
                visit,
                doc,
                range: node.text_range(),
                value,
                order,
            });
        }
    }

    /// Walk any subtree in source order, recording what the lexical state knows.
    fn walk_node(&mut self, visit: VisitId, node: &SyntaxNode) {
        let key = NodeKey {
            visit,
            offset: node.text_range().start(),
        };
        match node.kind() {
            SyntaxKind::MusicFunctionCall => {
                let order = self.next_order();
                self.lexical.orders.insert(key, order);
            }
            SyntaxKind::NoteEvent if is_pitch_argument(node) => {
                self.record_language(visit, node);
                return;
            }
            SyntaxKind::NoteEvent
            | SyntaxKind::ChordEvent
            | SyntaxKind::ChordModeNote
            | SyntaxKind::FigureGroup => {
                self.duration_event(visit, node);
                if node.kind() != SyntaxKind::FigureGroup {
                    self.record_language(visit, node);
                }
            }
            _ => {}
        }
        let lyric = node.kind() == SyntaxKind::LyricMusic;
        let mut previous_was_string = false;
        for element in node.children_with_tokens() {
            match element {
                SyntaxElement::Node(child) => {
                    if child.kind() == SyntaxKind::Duration && is_event_kind(node.kind()) {
                        continue;
                    }
                    previous_was_string = false;
                    self.walk_node(visit, &child);
                }
                SyntaxElement::Token(token) => {
                    if token.kind() == SyntaxKind::CommandWord {
                        let order = self.next_order();
                        self.lexical.orders.insert(
                            NodeKey {
                                visit,
                                offset: token.text_range().start(),
                            },
                            order,
                        );
                    }
                    // `"syllable"4` in lyric mode: a quoted syllable's duration is a bare number,
                    // and it sets the default duration like any other.
                    if lyric && previous_was_string && token.kind() == SyntaxKind::Unsigned {
                        if let Some(log) = token.text().parse().ok().and_then(log_for_numeric) {
                            self.duration = WrittenDuration {
                                log,
                                dots: 0,
                                multiplier: Rational::from_integer(1),
                            };
                        }
                    }
                    if token.kind() != SyntaxKind::Whitespace {
                        previous_was_string = token.kind() == SyntaxKind::String;
                    }
                }
            }
        }
    }

    fn record_language(&mut self, visit: VisitId, node: &SyntaxNode) {
        let words: Vec<TextSize> = if node.kind() == SyntaxKind::ChordEvent {
            node.children()
                .filter(|child| child.kind() == SyntaxKind::ChordPitch)
                .filter_map(|child| child.first_token())
                .map(|token| token.text_range().start())
                .collect()
        } else {
            node.first_token()
                .map(|token| token.text_range().start())
                .into_iter()
                .collect()
        };
        for offset in words {
            self.lexical
                .languages
                .insert(NodeKey { visit, offset }, self.language.clone());
        }
    }

    fn duration_event(&mut self, visit: VisitId, node: &SyntaxNode) {
        let written_node = node
            .children()
            .find(|child| child.kind() == SyntaxKind::Duration);
        let written = written_node.as_ref().and_then(|child| {
            DurationNode::cast(child.clone()).and_then(|duration| read_duration(&duration))
        });
        if written_node.is_some() && written.is_none() {
            self.opaque(
                self.analysis.visits[visit].doc,
                visit,
                node.text_range(),
                OpaqueReason::Limit,
            );
        }
        if let Some(written) = written {
            self.duration = written;
        }
        let key = NodeKey {
            visit,
            offset: node.text_range().start(),
        };
        self.analysis.lexical_events.push(key);
        self.analysis.durations.insert(
            key,
            DurationFact {
                written,
                effective: self.duration,
                written_range: written_node.as_ref().map(SyntaxNode::text_range),
                insertion_point: duration_insertion_point(node),
                insertable: matches!(node.kind(), SyntaxKind::NoteEvent | SyntaxKind::ChordEvent)
                    && !has_mode_ancestor(node),
                range: node.text_range(),
            },
        );
    }

    fn opaque(&mut self, doc: DocIndex, visit: VisitId, range: TextRange, reason: OpaqueReason) {
        self.analysis.opaque.push(OpaqueConstruct {
            doc,
            visit,
            range,
            reason,
            root: None,
        });
    }
}

/// Whether a node is inside lyric, chord, drum or figure mode.
pub(super) fn has_mode_ancestor(node: &SyntaxNode) -> bool {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if matches!(
            ancestor.kind(),
            SyntaxKind::LyricMusic
                | SyntaxKind::ChordModeMusic
                | SyntaxKind::DrumModeMusic
                | SyntaxKind::FigureModeMusic
        ) {
            return true;
        }
        current = ancestor.parent();
    }
    false
}

fn is_event_kind(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::NoteEvent
            | SyntaxKind::ChordEvent
            | SyntaxKind::ChordModeNote
            | SyntaxKind::FigureGroup
    )
}

/// Whether an assignment's value is music an unreferenced definition should be evaluated as.
fn is_music_value(node: &SyntaxNode) -> bool {
    matches!(
        node.kind(),
        SyntaxKind::SequentialMusic
            | SyntaxKind::SimultaneousMusic
            | SyntaxKind::MusicFunctionCall
            | SyntaxKind::NewContextExpr
            | SyntaxKind::RepeatExpr
            | SyntaxKind::TupletExpr
            | SyntaxKind::NoteEvent
            | SyntaxKind::ChordEvent
    )
}

/// Where a duration goes when one is added: after the word, its octave marks, a chord's `>`, or
/// an existing duration — before any postfix text, which in this tree is a sibling anyway.
fn duration_insertion_point(node: &SyntaxNode) -> TextSize {
    node.children_with_tokens()
        .filter(|element| element.kind() != SyntaxKind::Duration)
        .filter(|element| element.kind() != SyntaxKind::Whitespace)
        .last()
        .map_or_else(
            || node.text_range().end(),
            |element| element.text_range().end(),
        )
}

/// A written duration node's value, or `None` if it is not one LilyPond accepts or this crate can
/// compute with.
pub(super) fn read_duration(duration: &DurationNode) -> Option<WrittenDuration> {
    let length = duration.length()?;
    let log = match length.kind() {
        SyntaxKind::Unsigned => log_for_numeric(length.text().parse().ok()?)?,
        _ => log_for_named(length.text())?,
    };
    if log > 12 {
        return None;
    }
    let dots = u8::try_from(duration.augmentation_dots()).ok()?;
    let numerator: i64 = match duration.multiplier_numerator() {
        Some(token) => token.text().parse().ok()?,
        None => 1,
    };
    let denominator: i64 = match duration.multiplier_denominator() {
        Some(token) => token.text().parse().ok()?,
        None => 1,
    };
    if numerator == 0 || denominator == 0 || numerator > 1 << 20 || denominator > 1 << 20 {
        return None;
    }
    Some(WrittenDuration {
        log,
        dots,
        multiplier: Rational::new(numerator, denominator),
    })
}

/// Whether a note-event node is a command's pitch *argument* (`\relative c'`, `\key d`) rather
/// than music — which decides whether it takes part in duration inheritance at all.
pub(super) fn is_pitch_argument(node: &SyntaxNode) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    if parent.kind() != SyntaxKind::MusicFunctionCall {
        return false;
    }
    let Some(name) = parent
        .first_token()
        .map(|token| token.text().trim_start_matches('\\').to_owned())
    else {
        return false;
    };
    let children: Vec<SyntaxNode> = parent.children().collect();
    let position = children
        .iter()
        .position(|child| child.text_range() == node.text_range());
    let Some(position) = position else {
        return false;
    };
    match name.as_str() {
        "key" | "transposition" => true,
        "relative" | "fixed" => children.len() >= 2 && position == 0,
        "transpose" => children.len() >= 3 && position < 2,
        _ => false,
    }
}
