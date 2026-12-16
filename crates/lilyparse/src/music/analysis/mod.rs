// SPDX-License-Identifier: MIT OR Apache-2.0

//! Static interpretation of written music: every note's absolute pitch, effective duration and
//! moment, read from source without running LilyPond.
//!
//! # What this is for
//!
//! A transformation that claims to preserve meaning must be able to say what the meaning *was* and
//! what it *is* afterwards. This module is that measurement: [`analyze`] walks a compilation unit
//! and reports, for every musical event it can model, the pitches LilyPond would read and the
//! moment and length it would give them. [`crate::transform`] computes its edits from these facts,
//! and then verify them by analysing the edited source again and comparing.
//!
//! # LilyPond's rules, as observed
//!
//! Each rule below was observed with `\displayLilyMusic` against LilyPond 2.26.0, and
//! `tests/music_analysis_oracle.rs` re-asserts them against the installed binary:
//!
//! - **A duration left out repeats the previous one in *source* order**, across assignments,
//!   `\score` blocks and `\include`d text alike — `vb = { c2 } vc = { d }` gives `d2`. It is a
//!   property of the parser, not of the music tree, so it is computed by a lexical pass
//!   before anything is evaluated. A multiplier repeats with it (`c4*2/3 d` gives
//!   `d4*2/3`); a tuplet's span duration (`\tuplet 3/2 4`) does not set it.
//! - **`\relative` without a pitch starts from `f`** below middle C, which is what makes its first
//!   note read as absolute.
//! - **Inside a chord** each pitch is relative to the one before it, and **after a chord** the
//!   reference is the chord's *first* pitch (`<c g' e'>2 f` gives `f'`).
//! - **Simultaneous music is chained** in written order: each branch starts from where the
//!   previous one ended, and so does the music after `>>`.
//! - **`\absolute`, `\fixed` and a nested `\relative` are insulated**: the outer reference after
//!   them is what it was before them.
//! - **A variable reference is relativised where it is used**, since its value is copied into the
//!   music tree before `\relative` processes it — so one written note can mean different pitches
//!   in different places, which [`SiteVisit`] records rather than hides.
//! - **`\transpose` inside `\relative`** is transposed *before* the relative conversion sees it,
//!   and is reported [`OpaqueReason::TransposeInsideRelative`] rather than modelled: the result is
//!   rarely what its author meant, and no transformation should build on a guess about it.
//!
//! # Honest about what it cannot model
//!
//! Scheme-generated music, music functions whose arguments this crate cannot parse, the lyric,
//! chord, drum and figure modes, and unresolvable references are reported as
//! [`OpaqueConstruct`]s. After one, the time and the relative reference that follow in the same
//! music are *unknown* — [`Event::start`] and [`SiteVisit::resolved`] are `None` — never guessed.

mod arith;
mod evaluate;
mod lexical;

use std::collections::BTreeMap;

use lilycore::span::{TextRange, TextSize};

use crate::builtins::BuiltinDb;
use crate::music::{Moment, Pitch, Rational};
use crate::syntax::SyntaxNode;

pub use arith::{checked_add, checked_mul};

/// Index of a document in [`AnalysisInput::documents`].
pub type DocIndex = usize;

/// One parsed document of a compilation unit.
#[derive(Debug, Clone)]
pub struct UnitDocument {
    /// The document's syntax tree, parsed with the builtin database so that commands with a
    /// fixed shape (`\relative`, `\transpose`, `\fixed`) own their arguments.
    pub root: SyntaxNode,
    /// Where each `\include` statement leads, keyed by the statement's start offset. An include
    /// absent from this map is unresolved: its text is unknown to the analysis.
    pub includes: BTreeMap<TextSize, DocIndex>,
}

/// What [`analyze`] reads.
#[derive(Debug, Clone, Copy)]
pub struct AnalysisInput<'a> {
    /// Every document the caller could resolve.
    pub documents: &'a [UnitDocument],
    /// The document the compilation starts from.
    pub entry: DocIndex,
    /// The builtin database for the release being analysed: note-name tables and the music
    /// functions whose arguments decide whether a command is harmless.
    pub db: &'a BuiltinDb,
}

/// One pass through a document's text. A document included twice is visited twice, and the
/// durations and languages in force can differ between the two visits.
pub type VisitId = usize;

/// A document visit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    /// The document visited.
    pub doc: DocIndex,
    /// The visit and include statement offset this visit was entered from; `None` for the entry.
    pub included_from: Option<(VisitId, TextSize)>,
}

/// A duration as LilyPond's parser stores it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct WrittenDuration {
    /// The base-length log (`2` for a quarter).
    pub log: i8,
    /// Augmentation dots.
    pub dots: u8,
    /// The `*n/d` multiplier, `1` when none was written.
    pub multiplier: Rational,
}

impl WrittenDuration {
    /// LilyPond's starting duration: a quarter note.
    #[must_use]
    pub fn quarter() -> Self {
        Self {
            log: 2,
            dots: 0,
            multiplier: Rational::from_integer(1),
        }
    }

    /// The length in whole notes, or `None` if it does not fit this crate's exact arithmetic.
    #[must_use]
    pub fn length(&self) -> Option<Rational> {
        if !(-3..=12).contains(&self.log) || self.dots > 8 {
            return None;
        }
        let duration = crate::music::Duration::new(self.log)
            .with_dots(self.dots)
            .with_multiplier(Rational::from_integer(1));
        checked_mul(duration.length(), self.multiplier)
    }

    /// The duration rendered as LilyPond source: `4`, `8.`, `\breve`, `2*3/4`.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = match self.log {
            -3 => "\\maxima".to_owned(),
            -2 => "\\longa".to_owned(),
            -1 => "\\breve".to_owned(),
            log => (1u32 << log.clamp(0, 30)).to_string(),
        };
        for _ in 0..self.dots {
            out.push('.');
        }
        if self.multiplier != Rational::from_integer(1) {
            out.push('*');
            out.push_str(&self.multiplier.numer().to_string());
            if *self.multiplier.denom() != 1 {
                out.push('/');
                out.push_str(&self.multiplier.denom().to_string());
            }
        }
        out
    }
}

/// The duration fact for one event node, from the lexical pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationFact {
    /// The duration written on the node, if any.
    pub written: Option<WrittenDuration>,
    /// The duration in force: `written`, or the previous event's in source order.
    pub effective: WrittenDuration,
    /// The written duration's node range, if any.
    pub written_range: Option<TextRange>,
    /// Where a duration would be inserted if one were written: just after the pitch word, its
    /// octave marks and any other text that precedes a duration.
    pub insertion_point: TextSize,
    /// Whether a duration can be written there by a transformation: a note, rest, skip or chord in
    /// ordinary music. A lyric syllable, a chord-mode chord or a figure group is read in a mode
    /// whose duration syntax this crate does not rewrite.
    pub insertable: bool,
    /// The event node's range.
    pub range: TextRange,
}

/// A node identified within one visit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct NodeKey {
    /// The visit.
    pub visit: VisitId,
    /// The node's start offset in its document.
    pub offset: TextSize,
}

/// A top-level variable definition, in lexical order.
#[derive(Debug, Clone)]
pub struct Definition {
    /// The variable name, without a backslash.
    pub name: String,
    /// The visit whose text contains the definition.
    pub visit: VisitId,
    /// The document containing it.
    pub doc: DocIndex,
    /// The whole `name = value` range.
    pub range: TextRange,
    /// The value, when it is a node (music, markup, Scheme); `None` for a bare token.
    pub value: Option<SyntaxNode>,
    /// The lexical order of the definition across the whole unit.
    pub order: u64,
    /// Whether any `\name` reference to it exists in the unit.
    pub referenced: bool,
}

/// What a root is, so the same root can be found again after an edit.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum RootKey {
    /// The `ordinal`-th top-level music item (a `\score`, a `\book`, bare music) of a document.
    Music {
        /// The document.
        doc: DocIndex,
        /// Zero-based among that document's top-level music items.
        ordinal: usize,
    },
    /// An unreferenced variable definition, evaluated on its own.
    Definition {
        /// The variable name.
        name: String,
        /// Zero-based among the unit's definitions of that name.
        occurrence: usize,
    },
}

/// One evaluated root: the music a compilation would actually produce from it.
#[derive(Debug, Clone)]
pub struct Root {
    /// Identity across edits.
    pub key: RootKey,
    /// The visit whose text contains it.
    pub visit: VisitId,
    /// Its range.
    pub range: TextRange,
    /// Events, in evaluation (written) order.
    pub events: Vec<Event>,
}

/// What an event is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    /// A note. `pitch` is `None` when its relative reference or its spelling is unknown.
    Note {
        /// The sounding pitch.
        pitch: Option<Pitch>,
    },
    /// A chord, or a `q` repeating one.
    Chord {
        /// The sounding pitches, in written order.
        pitches: Vec<Option<Pitch>>,
        /// Whether it was written as `q`.
        repetition: bool,
    },
    /// A rest, optionally positioned with `\rest`.
    Rest {
        /// The position pitch of a `c\rest`.
        pitch: Option<Pitch>,
    },
    /// A multi-measure rest, `R`.
    MultiMeasureRest,
    /// A skip, `s`.
    Skip,
}

/// One musical event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The document containing its text.
    pub doc: DocIndex,
    /// The visit containing its text.
    pub visit: VisitId,
    /// The event node's range.
    pub range: TextRange,
    /// What it is.
    pub kind: EventKind,
    /// When it starts, or `None` after something whose length is unknown.
    pub start: Option<Moment>,
    /// Its length in whole notes, tuplets applied; `None` if unknown.
    pub length: Option<Rational>,
    /// Whether a `~` follows it.
    pub tied: bool,
    /// Whether it was reached through a variable reference.
    pub expanded: bool,
    /// Whether it is inside a grace construct.
    pub grace: bool,
}

/// The role of a pitch word.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SiteRole {
    /// A note's pitch.
    Note,
    /// The `index`-th pitch of a chord.
    ChordMember {
        /// Zero-based position in the chord.
        index: usize,
    },
    /// The position of a `c\rest`.
    RestPosition,
    /// `\relative`'s starting pitch.
    RelativeStart,
    /// `\fixed`'s octave pitch.
    FixedOctave,
    /// `\transpose`'s first pitch.
    TransposeFrom,
    /// `\transpose`'s second pitch.
    TransposeTo,
    /// `\key`'s tonic.
    KeyTonic,
}

impl SiteRole {
    /// Whether the word is part of the music, as opposed to an argument of a command.
    #[must_use]
    pub fn is_music(self) -> bool {
        matches!(
            self,
            Self::Note | Self::ChordMember { .. } | Self::RestPosition
        )
    }
}

/// How a pitch word's octave is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OctaveMode {
    /// Marks are counted from the table's octave.
    Absolute,
    /// Relative to [`SiteVisit::reference`], in scope `scope`.
    Relative {
        /// The `\relative` scope.
        scope: usize,
    },
    /// Within the octave of `\fixed`'s pitch.
    Fixed {
        /// That octave, in [`Pitch::octave`] numbering.
        octave: i32,
    },
}

/// What a relative-mode pitch is read against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reference {
    /// The scope's start: its written pitch, or `f` when none was written.
    ScopeStart,
    /// Another site visit.
    Site(usize),
    /// Unknown, after an opaque construct.
    Unknown,
}

/// One evaluation of one pitch word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteVisit {
    /// The document.
    pub doc: DocIndex,
    /// The visit containing the word.
    pub visit: VisitId,
    /// The pitch word.
    pub word: TextRange,
    /// The word's text.
    pub word_text: String,
    /// The octave marks, or an empty range just after the word.
    pub marks: TextRange,
    /// Net octave marks written.
    pub mark_count: i32,
    /// The word's role.
    pub role: SiteRole,
    /// The language the word is read in.
    pub language: String,
    /// The table's pitch for the word, with no marks; `None` if the language does not spell it.
    pub spelled: Option<Pitch>,
    /// How the octave is read.
    pub mode: OctaveMode,
    /// For [`OctaveMode::Relative`], what it is read against.
    pub reference: Reference,
    /// The pitch after the octave mode, before any transposition.
    pub resolved: Option<Pitch>,
    /// Transpositions applied outside it, innermost first.
    pub transpositions: Vec<crate::music::transpose::Interval>,
    /// The index of the root it was evaluated in.
    pub root: usize,
    /// Whether it was reached through a variable reference.
    pub expanded: bool,
}

/// One `\relative` scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelativeScope {
    /// The document containing the call.
    pub doc: DocIndex,
    /// The visit containing the call.
    pub visit: VisitId,
    /// The `\relative` call's range.
    pub range: TextRange,
    /// The site visit of the starting pitch, if written.
    pub start_site: Option<usize>,
    /// The starting reference: the written pitch, or `f`.
    pub start: Option<Pitch>,
}

/// Why a construct could not be modelled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpaqueReason {
    /// Music produced by embedded Scheme.
    SchemeMusic,
    /// A command this crate cannot parse the arguments of, or whose effect on music it does not
    /// model.
    UnmodelledCommand(String),
    /// A `\name` that no definition or builtin resolves.
    UnresolvedReference(String),
    /// Lyric, chord, drum or figure mode.
    UnmodelledMode,
    /// `\transpose` inside `\relative`.
    TransposeInsideRelative,
    /// A note word the active language does not spell.
    UnknownPitch(String),
    /// `q` with no chord before it.
    RepetitionWithoutChord,
    /// Text the parser could not read.
    SyntaxError,
    /// Nesting or expansion deeper than this crate follows, or arithmetic beyond its range.
    Limit,
    /// An `\include` cycle.
    IncludeCycle,
}

/// A construct the analysis could not model, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpaqueConstruct {
    /// The document.
    pub doc: DocIndex,
    /// The visit.
    pub visit: VisitId,
    /// The construct.
    pub range: TextRange,
    /// Why.
    pub reason: OpaqueReason,
    /// The root it was met in, if any.
    pub root: Option<usize>,
}

/// Everything [`analyze`] found.
#[derive(Debug, Clone, Default)]
pub struct MusicAnalysis {
    /// Document visits, the entry first.
    pub visits: Vec<Visit>,
    /// Duration facts for every duration-bearing event node.
    pub durations: BTreeMap<NodeKey, DurationFact>,
    /// Event nodes in source order across the whole unit, as visited.
    pub lexical_events: Vec<NodeKey>,
    /// Variable definitions in lexical order.
    pub definitions: Vec<Definition>,
    /// Evaluated roots, in lexical order.
    pub roots: Vec<Root>,
    /// Every pitch-word evaluation.
    pub sites: Vec<SiteVisit>,
    /// Every `\relative` scope evaluated.
    pub scopes: Vec<RelativeScope>,
    /// Everything that could not be modelled.
    pub opaque: Vec<OpaqueConstruct>,
    /// The language every pitch word is read in, keyed by the word's visit and start — including
    /// words no root evaluates.
    pub word_languages: BTreeMap<NodeKey, String>,
    /// The lexical order of every top-level music item and command word, keyed by visit and start:
    /// a `\name` means the latest [`Definition`] whose [`Definition::order`] is smaller.
    pub orders: BTreeMap<NodeKey, u64>,
}

impl MusicAnalysis {
    /// The definition `name` means where the command word at `key` is written.
    #[must_use]
    pub fn resolve(&self, name: &str, key: NodeKey) -> Option<&Definition> {
        let order = self.orders.get(&key).copied()?;
        self.definitions
            .iter()
            .filter(|definition| definition.name == name && definition.order < order)
            .max_by_key(|definition| definition.order)
    }
}

impl MusicAnalysis {
    /// The duration fact for a node.
    #[must_use]
    pub fn duration(&self, visit: VisitId, offset: TextSize) -> Option<&DurationFact> {
        self.durations.get(&NodeKey { visit, offset })
    }

    /// Every site visit of the word starting at `offset` in `doc`.
    pub fn sites_at(
        &self,
        doc: DocIndex,
        offset: TextSize,
    ) -> impl Iterator<Item = (usize, &SiteVisit)> + '_ {
        self.sites
            .iter()
            .enumerate()
            .filter(move |(_, site)| site.doc == doc && site.word.start() == offset)
    }

    /// Opaque constructs whose range intersects `range` in `doc`.
    pub fn opaque_within(
        &self,
        doc: DocIndex,
        range: TextRange,
    ) -> impl Iterator<Item = &OpaqueConstruct> + '_ {
        self.opaque
            .iter()
            .filter(move |item| item.doc == doc && item.range.intersects(range))
    }
}

/// Analyse a compilation unit.
///
/// Total: every input produces an analysis, however much of it is opaque.
#[must_use]
pub fn analyze(input: AnalysisInput<'_>) -> MusicAnalysis {
    let mut analysis = MusicAnalysis::default();
    let lexical = lexical::walk(input, &mut analysis);
    evaluate::evaluate_roots(input, &lexical, &mut analysis);
    analysis.word_languages = lexical.languages;
    analysis.orders = lexical.orders;
    analysis
}

#[cfg(test)]
mod tests;
