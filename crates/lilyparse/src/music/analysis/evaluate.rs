// SPDX-License-Identifier: MIT OR Apache-2.0

//! The structural pass: evaluate each root's music tree — octave modes, transpositions, tuplets,
//! grace notes, repeats, simultaneous music and variable expansion — into events and pitch-site
//! visits. See the module documentation of [`super`] for the rules, and where each was observed.

use lilycore::span::{TextRange, TextSize};

use super::lexical::{is_pitch_argument, LexRoot, Lexical};
use super::{
    checked_add, checked_mul, AnalysisInput, DocIndex, Event, EventKind, MusicAnalysis, NodeKey,
    OctaveMode, OpaqueConstruct, OpaqueReason, Reference, RelativeScope, Root, SiteRole, SiteVisit,
    VisitId,
};
use crate::ast::{AstNode, NewContext, Repeat, Tuplet};
use crate::builtins::db::is_extra_command;
use crate::music::relative::resolve_relative_pitch;
use crate::music::transpose::{transpose, Interval};
use crate::music::{resolve_pitch, Moment, Pitch, Rational, DEFAULT_LANGUAGE};
use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

/// Variable expansion depth followed before [`OpaqueReason::Limit`].
const MAX_EXPANSION_DEPTH: usize = 16;
/// Tuplet nesting followed before [`OpaqueReason::Limit`].
const MAX_TUPLET_DEPTH: usize = 6;
/// The largest tuplet numerator or denominator, and repeat count, modelled.
const MAX_RATIO_PART: i64 = 256;

/// `f` below middle C: `\relative`'s reference when no pitch is written.
fn default_relative_reference() -> Pitch {
    Pitch {
        octave: -1,
        notename: 3,
        alteration: Rational::from_integer(0),
    }
}

#[derive(Debug, Clone)]
struct Env {
    visit: VisitId,
    doc: DocIndex,
    mode: OctaveMode,
    transpositions: Vec<Interval>,
    tuplet: Rational,
    tuplet_depth: usize,
    grace: bool,
    expanded: bool,
    depth: usize,
}

#[derive(Debug, Clone)]
struct Relative {
    pitch: Option<Pitch>,
    reference: Reference,
}

#[derive(Debug, Clone)]
struct State {
    cursor: Option<Moment>,
    relative: Option<Relative>,
    last_chord: Option<Vec<Option<Pitch>>>,
    last_event: Option<usize>,
}

struct Evaluator<'a, 'b> {
    input: AnalysisInput<'a>,
    lexical: &'b Lexical,
    analysis: &'b mut MusicAnalysis,
    root: usize,
    events: Vec<Event>,
}

pub(super) fn evaluate_roots(
    input: AnalysisInput<'_>,
    lexical: &Lexical,
    analysis: &mut MusicAnalysis,
) {
    for (index, LexRoot { visit, node, key }) in lexical.roots.iter().enumerate() {
        let doc = analysis.visits[*visit].doc;
        let mut evaluator = Evaluator {
            input,
            lexical,
            analysis,
            root: index,
            events: Vec::new(),
        };
        let env = Env {
            visit: *visit,
            doc,
            mode: OctaveMode::Absolute,
            transpositions: Vec::new(),
            tuplet: Rational::from_integer(1),
            tuplet_depth: 0,
            grace: false,
            expanded: false,
            depth: 0,
        };
        let mut state = State {
            cursor: Some(Moment::zero()),
            relative: None,
            last_chord: None,
            last_event: None,
        };
        evaluator.root_item(&env, &mut state, node);
        let events = evaluator.events;
        analysis.roots.push(Root {
            key: key.clone(),
            visit: *visit,
            range: node.text_range(),
            events,
        });
    }
}

fn command_name(node: &SyntaxNode) -> String {
    node.first_token()
        .map(|token| token.text().trim_start_matches('\\').to_owned())
        .unwrap_or_default()
}

fn is_music_node(kind: SyntaxKind) -> bool {
    !matches!(
        kind,
        SyntaxKind::Duration
            | SyntaxKind::WithBlock
            | SyntaxKind::HeaderBlock
            | SyntaxKind::LayoutBlock
            | SyntaxKind::PaperBlock
            | SyntaxKind::MidiBlock
            | SyntaxKind::PropertyPath
            | SyntaxKind::ChordPitch
    )
}

impl Evaluator<'_, '_> {
    fn opaque(&mut self, env: &Env, state: &mut State, range: TextRange, reason: OpaqueReason) {
        self.analysis.opaque.push(OpaqueConstruct {
            doc: env.doc,
            visit: env.visit,
            range,
            reason,
            root: Some(self.root),
        });
        state.cursor = None;
        if let Some(relative) = &mut state.relative {
            relative.pitch = None;
            relative.reference = Reference::Unknown;
        }
        state.last_chord = None;
    }

    fn root_item(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::ScoreBlock => {
                for child in node.children().filter(|child| is_music_node(child.kind())) {
                    self.music(env, state, &child);
                }
            }
            SyntaxKind::BookBlock | SyntaxKind::BookPartBlock => {
                for child in node.children().filter(|child| is_music_node(child.kind())) {
                    state.cursor = Some(Moment::zero());
                    self.root_item(env, state, &child);
                }
            }
            _ => self.music(env, state, node),
        }
    }

    fn music(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        match node.kind() {
            SyntaxKind::SequentialMusic => self.sequence(env, state, node),
            SyntaxKind::SimultaneousMusic => self.simultaneous(env, state, node),
            SyntaxKind::NoteEvent => self.note(env, state, node, false),
            SyntaxKind::ChordEvent => self.chord(env, state, node),
            SyntaxKind::MusicFunctionCall => self.call(env, state, node),
            SyntaxKind::TupletExpr => self.tuplet(env, state, node),
            SyntaxKind::RepeatExpr => self.repeat(env, state, node),
            SyntaxKind::NewContextExpr => {
                if let Some(body) =
                    NewContext::cast(node.clone()).and_then(|context| context.music())
                {
                    if body.kind() != SyntaxKind::WithBlock {
                        self.music(env, state, &body);
                    }
                }
            }
            SyntaxKind::LyricMusic => {
                if !matches!(command_name(node).as_str(), "lyricsto" | "addlyrics") {
                    self.opaque(env, state, node.text_range(), OpaqueReason::UnmodelledMode);
                }
            }
            SyntaxKind::ChordModeMusic
            | SyntaxKind::DrumModeMusic
            | SyntaxKind::FigureModeMusic => {
                self.opaque(env, state, node.text_range(), OpaqueReason::UnmodelledMode);
            }
            SyntaxKind::SchemeExpr => {
                self.opaque(env, state, node.text_range(), OpaqueReason::SchemeMusic);
            }
            SyntaxKind::ErrorNode => {
                self.opaque(env, state, node.text_range(), OpaqueReason::SyntaxError);
            }
            // Statements, postfix events, markup, blocks: no time, no pitch.
            _ => {}
        }
    }

    fn sequence(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let elements: Vec<SyntaxElement> = node
            .children_with_tokens()
            .filter(|element| element.kind() != SyntaxKind::Whitespace)
            .collect();
        for (index, element) in elements.iter().enumerate() {
            match element {
                SyntaxElement::Node(child) => {
                    if child.kind() == SyntaxKind::NoteEvent {
                        let pitched_rest = elements.get(index + 1).is_some_and(|next| {
                            next.as_node().is_some_and(|next| {
                                next.kind() == SyntaxKind::MusicFunctionCall
                                    && command_name(next) == "rest"
                            })
                        });
                        self.note(env, state, child, pitched_rest);
                    } else {
                        self.music(env, state, child);
                    }
                }
                SyntaxElement::Token(token) => {
                    if token.kind() == SyntaxKind::Punct && token.text() == "~" {
                        if let Some(last) = state.last_event {
                            if let Some(event) = self.events.get_mut(last) {
                                event.tied = true;
                            }
                        }
                    }
                    // A number after a command is its argument (`\partial 8`). After anything
                    // else it is a duration written apart from its note (`c 4`), or a pitchless
                    // duration — LilyPond reads both, this crate's tree does not attach them.
                    let after_command = elements[..index]
                        .iter()
                        .rev()
                        .find(|previous| {
                            !matches!(
                                previous.kind(),
                                SyntaxKind::LineComment | SyntaxKind::BlockComment
                            )
                        })
                        .is_some_and(|previous| previous.kind() == SyntaxKind::MusicFunctionCall);
                    if token.kind() == SyntaxKind::Unsigned && !after_command {
                        self.opaque(env, state, token.text_range(), OpaqueReason::SyntaxError);
                    }
                }
            }
        }
    }

    fn simultaneous(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let mut voices: Vec<Vec<SyntaxElement>> = vec![Vec::new()];
        let separated = node.children_with_tokens().any(|element| {
            element.kind() == SyntaxKind::Shorthand
                && element.as_token().is_some_and(|t| t.text() == "\\\\")
        });
        for element in node.children_with_tokens() {
            if element.kind() == SyntaxKind::Whitespace {
                continue;
            }
            let is_separator = element.as_token().is_some_and(|token| {
                token.kind() == SyntaxKind::Shorthand && token.text() == "\\\\"
            });
            if is_separator {
                voices.push(Vec::new());
                continue;
            }
            if separated {
                if let Some(voice) = voices.last_mut() {
                    voice.push(element);
                }
            } else if element.as_node().is_some() {
                voices.push(vec![element]);
            }
        }
        let start = state.cursor;
        let mut end = start;
        for voice in voices.into_iter().filter(|voice| !voice.is_empty()) {
            state.cursor = start;
            for element in &voice {
                match element {
                    SyntaxElement::Node(child) => self.music(env, state, child),
                    SyntaxElement::Token(token) if token.text() == "~" => {
                        if let Some(event) =
                            state.last_event.and_then(|last| self.events.get_mut(last))
                        {
                            event.tied = true;
                        }
                    }
                    SyntaxElement::Token(_) => {}
                }
            }
            end = match (end, state.cursor) {
                (Some(a), Some(b)) => Some(a.max(b)),
                _ => None,
            };
        }
        state.cursor = end;
    }

    fn language(&self, env: &Env, offset: TextSize) -> String {
        self.lexical
            .languages
            .get(&NodeKey {
                visit: env.visit,
                offset,
            })
            .cloned()
            .unwrap_or_else(|| DEFAULT_LANGUAGE.to_owned())
    }

    /// Record one pitch word and resolve it under `mode`, against `relative_to` or, when that is
    /// `None`, the current relative state. Returns the site index and the resolved pitch.
    #[allow(clippy::too_many_arguments)] // Each is one independent fact about the word being read.
    fn site(
        &mut self,
        env: &Env,
        state: &mut State,
        word: &SyntaxToken,
        marks: &[SyntaxToken],
        role: SiteRole,
        mode: OctaveMode,
        relative_to: Option<Relative>,
    ) -> (usize, Option<Pitch>) {
        let language = self.language(env, word.text_range().start());
        let table = self
            .input
            .db
            .pitch_names(&language)
            .or_else(|| self.input.db.pitch_names(DEFAULT_LANGUAGE));
        let spelled = table.and_then(|table| resolve_pitch(word.text(), table));
        let mark_count: i32 = marks
            .iter()
            .map(|mark| if mark.text() == "'" { 1 } else { -1 })
            .sum();
        let marks_range = match (marks.first(), marks.last()) {
            (Some(first), Some(last)) => {
                TextRange::new(first.text_range().start(), last.text_range().end())
                    .unwrap_or_else(|_| TextRange::empty(word.text_range().end()))
            }
            _ => TextRange::empty(word.text_range().end()),
        };
        let (resolved, reference) = match mode {
            OctaveMode::Absolute => (
                spelled.map(|pitch| Pitch {
                    octave: pitch.octave + mark_count,
                    ..pitch
                }),
                Reference::ScopeStart,
            ),
            OctaveMode::Fixed { octave } => (
                spelled.map(|pitch| Pitch {
                    octave: pitch.octave + mark_count + octave + 1,
                    ..pitch
                }),
                Reference::ScopeStart,
            ),
            OctaveMode::Relative { .. } => {
                let relative = relative_to.or_else(|| state.relative.clone());
                match (relative, spelled) {
                    (
                        Some(Relative {
                            pitch: Some(previous),
                            reference,
                        }),
                        Some(spelled),
                    ) => (
                        Some(resolve_relative_pitch(
                            previous,
                            spelled.notename,
                            spelled.alteration,
                            mark_count,
                        )),
                        reference,
                    ),
                    (Some(Relative { reference, .. }), _) => (None, reference),
                    (None, _) => (None, Reference::Unknown),
                }
            }
        };
        let index = self.analysis.sites.len();
        self.analysis.sites.push(SiteVisit {
            doc: env.doc,
            visit: env.visit,
            word: word.text_range(),
            word_text: word.text().to_owned(),
            marks: marks_range,
            mark_count,
            role,
            language,
            spelled,
            mode,
            reference,
            resolved,
            transpositions: env.transpositions.clone(),
            root: self.root,
            expanded: env.expanded,
        });
        (index, resolved)
    }

    fn sounding(env: &Env, pitch: Option<Pitch>) -> Option<Pitch> {
        pitch.map(|pitch| {
            env.transpositions
                .iter()
                .fold(pitch, |pitch, interval| transpose(pitch, *interval))
        })
    }

    fn length(&self, env: &Env, node: &SyntaxNode) -> Option<Rational> {
        let fact = self.analysis.durations.get(&NodeKey {
            visit: env.visit,
            offset: node.text_range().start(),
        })?;
        checked_mul(fact.effective.length()?, env.tuplet)
    }

    fn push_event(&mut self, env: &Env, state: &mut State, node: &SyntaxNode, kind: EventKind) {
        let length = self.length(env, node);
        let start = state.cursor;
        self.events.push(Event {
            doc: env.doc,
            visit: env.visit,
            range: node.text_range(),
            kind,
            start,
            length,
            tied: false,
            expanded: env.expanded,
            grace: env.grace,
        });
        state.last_event = Some(self.events.len() - 1);
        state.cursor = match (start, length) {
            (Some(start), Some(length)) => advance(start, length, env.grace),
            _ => None,
        };
    }

    fn note(&mut self, env: &Env, state: &mut State, node: &SyntaxNode, pitched_rest: bool) {
        let Some(word) = node.first_token() else {
            return;
        };
        let marks: Vec<SyntaxToken> = node
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Punct && matches!(token.text(), "'" | ","))
            .collect();
        match word.text() {
            "r" => self.push_event(env, state, node, EventKind::Rest { pitch: None }),
            "R" => self.push_event(env, state, node, EventKind::MultiMeasureRest),
            "s" | "S" => self.push_event(env, state, node, EventKind::Skip),
            "q" => match state.last_chord.clone() {
                Some(pitches) => self.push_event(
                    env,
                    state,
                    node,
                    EventKind::Chord {
                        pitches,
                        repetition: true,
                    },
                ),
                None => self.opaque(
                    env,
                    state,
                    node.text_range(),
                    OpaqueReason::RepetitionWithoutChord,
                ),
            },
            _ => {
                let role = if pitched_rest {
                    SiteRole::RestPosition
                } else {
                    SiteRole::Note
                };
                let (site, resolved) = self.site(env, state, &word, &marks, role, env.mode, None);
                if self.analysis.sites[site].spelled.is_none() {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnknownPitch(word.text().to_owned()),
                    );
                    return;
                }
                if let Some(relative) = &mut state.relative {
                    if matches!(env.mode, OctaveMode::Relative { .. }) {
                        relative.pitch = resolved;
                        relative.reference = Reference::Site(site);
                    }
                }
                let pitch = Self::sounding(env, resolved);
                let kind = if pitched_rest {
                    EventKind::Rest { pitch }
                } else {
                    EventKind::Note { pitch }
                };
                self.push_event(env, state, node, kind);
            }
        }
    }

    fn chord(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let members: Vec<SyntaxNode> = node
            .children()
            .filter(|child| child.kind() == SyntaxKind::ChordPitch)
            .collect();
        let mut pitches = Vec::new();
        let mut previous: Option<Relative> = None;
        let mut first: Option<Relative> = None;
        for (index, member) in members.iter().enumerate() {
            let Some(word) = member.first_token() else {
                continue;
            };
            let marks: Vec<SyntaxToken> = member
                .children_with_tokens()
                .filter_map(|element| element.as_token().cloned())
                .filter(|token| {
                    token.kind() == SyntaxKind::Punct && matches!(token.text(), "'" | ",")
                })
                .collect();
            let (site, resolved) = self.site(
                env,
                state,
                &word,
                &marks,
                SiteRole::ChordMember { index },
                env.mode,
                previous.clone(),
            );
            if self.analysis.sites[site].spelled.is_none() {
                self.opaque(
                    env,
                    state,
                    node.text_range(),
                    OpaqueReason::UnknownPitch(word.text().to_owned()),
                );
                return;
            }
            let this = Relative {
                pitch: resolved,
                reference: Reference::Site(site),
            };
            if first.is_none() {
                first = Some(this.clone());
            }
            previous = Some(this);
            pitches.push(Self::sounding(env, resolved));
        }
        if matches!(env.mode, OctaveMode::Relative { .. }) {
            if let (Some(relative), Some(first)) = (&mut state.relative, first) {
                *relative = first;
            }
        }
        state.last_chord = Some(pitches.clone());
        self.push_event(
            env,
            state,
            node,
            EventKind::Chord {
                pitches,
                repetition: false,
            },
        );
        // `<c~ e~>` ties every pitch, which is the whole chord tied. A tie on only some of them is
        // not modelled.
        let ties = node
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.text() == "~")
            .count();
        if ties > 0 && ties == members.len() {
            if let Some(event) = state.last_event.and_then(|last| self.events.get_mut(last)) {
                event.tied = true;
            }
        }
    }

    fn pitch_argument_site(
        &mut self,
        env: &Env,
        state: &mut State,
        node: &SyntaxNode,
        role: SiteRole,
    ) -> Option<Pitch> {
        let word = node.first_token()?;
        let marks: Vec<SyntaxToken> = node
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Punct && matches!(token.text(), "'" | ","))
            .collect();
        let absolute = Env {
            mode: OctaveMode::Absolute,
            ..env.clone()
        };
        let (_, resolved) = self.site(
            &absolute,
            state,
            &word,
            &marks,
            role,
            OctaveMode::Absolute,
            None,
        );
        resolved
    }

    #[allow(clippy::too_many_lines)] // One arm per command with a fixed shape; each is short.
    fn call(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let name = command_name(node);
        let children: Vec<SyntaxNode> = node.children().collect();
        match name.as_str() {
            "relative" => self.relative(env, state, node, &children),
            "absolute" => {
                if let Some(body) = children.last() {
                    let inner = Env {
                        mode: OctaveMode::Absolute,
                        ..env.clone()
                    };
                    self.insulated(&inner, state, body);
                }
            }
            "fixed" => {
                let (Some(pitch_node), Some(body)) = (children.first(), children.last()) else {
                    return;
                };
                if children.len() < 2 || !is_pitch_argument(pitch_node) {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnmodelledCommand(name),
                    );
                    return;
                }
                let Some(pitch) =
                    self.pitch_argument_site(env, state, pitch_node, SiteRole::FixedOctave)
                else {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnknownPitch(pitch_node.text()),
                    );
                    return;
                };
                let inner = Env {
                    mode: OctaveMode::Fixed {
                        octave: pitch.octave,
                    },
                    ..env.clone()
                };
                self.insulated(&inner, state, body);
            }
            "transpose" => {
                if children.len() < 3
                    || !is_pitch_argument(&children[0])
                    || !is_pitch_argument(&children[1])
                {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnmodelledCommand(name),
                    );
                    return;
                }
                let from =
                    self.pitch_argument_site(env, state, &children[0], SiteRole::TransposeFrom);
                let to = self.pitch_argument_site(env, state, &children[1], SiteRole::TransposeTo);
                if matches!(env.mode, OctaveMode::Relative { .. }) {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::TransposeInsideRelative,
                    );
                    return;
                }
                let (Some(from), Some(to)) = (from, to) else {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnknownPitch(node.text()),
                    );
                    return;
                };
                let mut inner = env.clone();
                inner.transpositions.insert(0, Interval::between(from, to));
                if let Some(body) = children.last() {
                    self.music(&inner, state, body);
                }
            }
            "tag" => {
                if let Some(body) = children
                    .iter()
                    .rev()
                    .find(|child| child.kind() != SyntaxKind::SchemeExpr)
                {
                    self.music(env, state, body);
                } else {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnmodelledCommand(name),
                    );
                }
            }
            "grace" | "acciaccatura" | "appoggiatura" => {
                if let Some(body) = children.last() {
                    let at = state.cursor;
                    self.grace(env, state, body, at);
                }
            }
            "afterGrace" => self.after_grace(env, state, node, &children),
            "key" => {
                for child in children
                    .iter()
                    .filter(|child| child.kind() == SyntaxKind::NoteEvent)
                {
                    let _ = self.pitch_argument_site(env, state, child, SiteRole::KeyTonic);
                }
            }
            // `\partial` sets the measure position, not the moment; `\transposition` changes
            // only how MIDI and cue notes sound.
            "clef" | "time" | "tempo" | "rest" | "partial" | "transposition" => {}
            _ => self.reference(env, state, node, &name),
        }
    }

    /// Evaluate music whose relative reference does not leak out: `\absolute`, `\fixed`, a nested
    /// `\relative`.
    fn insulated(&mut self, inner: &Env, state: &mut State, body: &SyntaxNode) {
        let outer = state.relative.clone();
        self.music(inner, state, body);
        state.relative = outer;
    }

    fn relative(
        &mut self,
        env: &Env,
        state: &mut State,
        node: &SyntaxNode,
        children: &[SyntaxNode],
    ) {
        let Some(body) = children.last() else {
            return;
        };
        let written_start = children
            .first()
            .filter(|first| children.len() >= 2 && is_pitch_argument(first));
        let (start_site, start) = match written_start {
            Some(pitch_node) => {
                let before = self.analysis.sites.len();
                let pitch =
                    self.pitch_argument_site(env, state, pitch_node, SiteRole::RelativeStart);
                let site = (self.analysis.sites.len() > before).then_some(before);
                if pitch.is_none() {
                    self.opaque(
                        env,
                        state,
                        node.text_range(),
                        OpaqueReason::UnknownPitch(pitch_node.text()),
                    );
                    return;
                }
                (site, pitch)
            }
            None => (None, Some(default_relative_reference())),
        };
        let scope = self.analysis.scopes.len();
        self.analysis.scopes.push(RelativeScope {
            doc: env.doc,
            visit: env.visit,
            range: node.text_range(),
            start_site,
            start,
        });
        let inner = Env {
            mode: OctaveMode::Relative { scope },
            ..env.clone()
        };
        let outer = state.relative.replace(Relative {
            pitch: start,
            reference: Reference::ScopeStart,
        });
        self.music(&inner, state, body);
        state.relative = outer;
    }

    fn grace(&mut self, env: &Env, state: &mut State, body: &SyntaxNode, at: Option<Moment>) {
        let resume = state.cursor;
        let first = self.events.len();
        state.cursor = at.map(|moment| Moment {
            main: moment.main,
            grace: Rational::from_integer(0),
        });
        let inner = Env {
            grace: true,
            ..env.clone()
        };
        self.music(&inner, state, body);
        let total = state.cursor.map(|moment| moment.grace);
        for event in &mut self.events[first..] {
            event.start = match (event.start, total) {
                (Some(start), Some(total)) => {
                    checked_add(start.grace, -total).map(|grace| Moment {
                        main: start.main,
                        grace,
                    })
                }
                _ => None,
            };
        }
        state.cursor = if total.is_some() { resume } else { None };
    }

    fn after_grace(
        &mut self,
        env: &Env,
        state: &mut State,
        node: &SyntaxNode,
        children: &[SyntaxNode],
    ) {
        let fraction_redefined = self
            .analysis
            .definitions
            .iter()
            .any(|definition| definition.name == "afterGraceFraction");
        if children.len() != 2
            || fraction_redefined
            || children
                .iter()
                .any(|child| child.kind() == SyntaxKind::ErrorNode)
        {
            self.opaque(
                env,
                state,
                node.text_range(),
                OpaqueReason::UnmodelledCommand("afterGrace".to_owned()),
            );
            return;
        }
        let start = state.cursor;
        self.music(env, state, &children[0]);
        let end = state.cursor;
        let at = match (start, end) {
            (Some(start), Some(end)) => checked_add(end.main, -start.main)
                .and_then(|length| checked_mul(length, Rational::new(3, 4)))
                .and_then(|offset| checked_add(start.main, offset))
                .map(|main| Moment {
                    main,
                    grace: Rational::from_integer(0),
                }),
            _ => None,
        };
        self.grace(env, state, &children[1], at);
        state.cursor = if at.is_some() { end } else { None };
    }

    fn tuplet(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let Some(tuplet) = Tuplet::cast(node.clone()) else {
            return;
        };
        let parts = (
            tuplet
                .numerator()
                .and_then(|token| token.text().parse::<i64>().ok()),
            tuplet
                .denominator()
                .and_then(|token| token.text().parse::<i64>().ok()),
        );
        let (Some(numerator), Some(denominator)) = parts else {
            self.opaque(env, state, node.text_range(), OpaqueReason::SyntaxError);
            return;
        };
        if !(1..=MAX_RATIO_PART).contains(&numerator)
            || !(1..=MAX_RATIO_PART).contains(&denominator)
            || env.tuplet_depth >= MAX_TUPLET_DEPTH
        {
            self.opaque(env, state, node.text_range(), OpaqueReason::Limit);
            return;
        }
        let factor = if command_name(node) == "times" {
            Rational::new(numerator, denominator)
        } else {
            Rational::new(denominator, numerator)
        };
        let Some(scaled) = checked_mul(env.tuplet, factor) else {
            self.opaque(env, state, node.text_range(), OpaqueReason::Limit);
            return;
        };
        let Some(body) = tuplet.music() else {
            return;
        };
        let inner = Env {
            tuplet: scaled,
            tuplet_depth: env.tuplet_depth + 1,
            ..env.clone()
        };
        self.music(&inner, state, &body);
    }

    fn repeat(&mut self, env: &Env, state: &mut State, node: &SyntaxNode) {
        let Some(repeat) = Repeat::cast(node.clone()) else {
            return;
        };
        let kind = repeat
            .repeat_type()
            .map(|token| token.text().to_owned())
            .unwrap_or_default();
        let count = repeat
            .count()
            .and_then(|token| token.text().parse::<i64>().ok());
        let body = repeat.body().and_then(|element| element.as_node().cloned());
        let arms: Vec<SyntaxNode> = repeat
            .alternative()
            .map(|alternative| alternative.arms().map(|arm| arm.syntax().clone()).collect())
            .unwrap_or_default();
        let (Some(body), Some(count)) = (body, count) else {
            self.opaque(env, state, node.text_range(), OpaqueReason::SyntaxError);
            return;
        };
        if !(1..=MAX_RATIO_PART).contains(&count) {
            self.opaque(env, state, node.text_range(), OpaqueReason::Limit);
            return;
        }
        let start = state.cursor;
        self.music(env, state, &body);
        match kind.as_str() {
            "volta" | "segno" => {
                for arm in &arms {
                    self.music(env, state, arm);
                }
            }
            "unfold" | "percent" | "tremolo" if arms.is_empty() => {
                state.cursor = match (start, state.cursor) {
                    (Some(start), Some(end)) => checked_add(end.main, -start.main)
                        .and_then(|length| checked_mul(length, Rational::from_integer(count - 1)))
                        .and_then(|extra| checked_add(end.main, extra))
                        .map(|main| Moment {
                            main,
                            grace: end.grace,
                        }),
                    _ => None,
                };
            }
            _ => {
                for arm in &arms {
                    self.music(env, state, arm);
                }
                self.opaque(
                    env,
                    state,
                    node.text_range(),
                    OpaqueReason::UnmodelledCommand(format!("repeat {kind}")),
                );
            }
        }
    }

    fn reference(&mut self, env: &Env, state: &mut State, node: &SyntaxNode, name: &str) {
        let order = self
            .lexical
            .orders
            .get(&NodeKey {
                visit: env.visit,
                offset: node.text_range().start(),
            })
            .copied()
            .unwrap_or(0);
        let definition = self
            .analysis
            .definitions
            .iter()
            .filter(|definition| definition.name == name && definition.order < order)
            .max_by_key(|definition| definition.order)
            .cloned();
        if let Some(definition) = definition {
            let Some(value) = definition.value else {
                return; // a bare token value: a number, a string — not music.
            };
            if !is_music_value(value.kind()) {
                return;
            }
            if env.depth >= MAX_EXPANSION_DEPTH {
                self.opaque(env, state, node.text_range(), OpaqueReason::Limit);
                return;
            }
            let inner = Env {
                visit: definition.visit,
                doc: definition.doc,
                expanded: true,
                depth: env.depth + 1,
                ..env.clone()
            };
            self.music(&inner, state, &value);
            return;
        }
        let db = self.input.db;
        if db.predefined_music_event(name).is_some() || is_extra_command(name) {
            return;
        }
        if let Some(function) = db.music_function(name) {
            let touches_music = function.argument_predicates.iter().any(|predicate| {
                predicate.contains("music")
                    || predicate.contains("pitch")
                    || predicate.contains("duration")
            });
            if !touches_music {
                return;
            }
            self.opaque(
                env,
                state,
                node.text_range(),
                OpaqueReason::UnmodelledCommand(name.to_owned()),
            );
            return;
        }
        self.opaque(
            env,
            state,
            node.text_range(),
            OpaqueReason::UnresolvedReference(name.to_owned()),
        );
    }
}

fn is_music_value(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SequentialMusic
            | SyntaxKind::SimultaneousMusic
            | SyntaxKind::MusicFunctionCall
            | SyntaxKind::NewContextExpr
            | SyntaxKind::RepeatExpr
            | SyntaxKind::TupletExpr
            | SyntaxKind::NoteEvent
            | SyntaxKind::ChordEvent
            | SyntaxKind::LyricMusic
            | SyntaxKind::ChordModeMusic
            | SyntaxKind::DrumModeMusic
            | SyntaxKind::FigureModeMusic
            | SyntaxKind::SchemeExpr
    )
}

fn advance(start: Moment, length: Rational, grace: bool) -> Option<Moment> {
    if grace {
        checked_add(start.grace, length).map(|grace| Moment {
            main: start.main,
            grace,
        })
    } else {
        checked_add(start.main, length).map(|main| Moment {
            main,
            grace: start.grace,
        })
    }
}
