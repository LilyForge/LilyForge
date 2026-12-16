// SPDX-License-Identifier: MIT OR Apache-2.0

//! One [`AstNode`]/[`AstToken`] implementor per construct a consumer needs, including the handful
//! that cost nothing extra once the pattern exists (`LanguageDirective`, `Midi`, `ContextDef`,
//! `With`, `OverrideStmt`/`SetStmt`/`UnsetStmt`/`RevertStmt`/`TweakStmt`/
//! `OnceModifier`/`PropertyPath`, `Tuplet`, `NewContext`, `SchemeExpr`).
//!
//! # Constructs the parser does not wrap in a dedicated node
//!
//! Four constructs have no [`SyntaxKind`] of their own, because `crate::parser::music`'s "flat
//! siblings" design (see that module's own documentation) leaves them as bare tokens: a spanner
//! (`(` `)` `\( \)` `[` `]` `~`), a lyric syllable/hyphen/extender that is not itself a bare word,
//! and a string literal anywhere it appears. Each of these is an [`AstToken`] rather than an
//! [`AstNode`] — see `super::node`'s module documentation for why that second trait exists. Two
//! more (`Rest`, `Skip`) share [`SyntaxKind::NoteEvent`] with `Note` itself, because the grammar
//! does not decompose a note-mode word into pitch/rest/skip ("opaque, per finding 5" —
//! `crate::parser::music`'s [`SyntaxKind::NoteEvent`] doc comment); their `cast` recognises exactly
//! the spellings `r`/`R` (rest) and `s`/`S` (skip), which is a syntactic best guess, not the
//! semantic answer [`crate::semantic`]'s language-aware classification is — documented on each type
//! below. Similarly, `DrumModeNote` shares [`SyntaxKind::NoteEvent`] with `Note`: `\drummode`'s
//! body is parsed by the fully generic [`crate::parser::Parser::parse_generic_braced_body`], so a
//! drum note is, structurally, an ordinary note-mode word; `DrumModeNote::cast` additionally
//! confirms the nearest mode-boundary ancestor is [`SyntaxKind::DrumModeMusic`].

use lilycore::span::TextRange;

use crate::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};

use super::node::{
    braced_body, child, child_token, child_tokens, children, is_trivia, token_child_of_kind,
    AstNode, AstToken,
};

/// Declares a plain, one-`SyntaxKind` [`AstNode`] wrapper with no extra invariant on `cast` beyond
/// the kind check itself.
macro_rules! ast_node {
    ($(#[$meta:meta])* $name:ident, $kind:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub struct $name(SyntaxNode);

        impl AstNode for $name {
            fn can_cast(kind: SyntaxKind) -> bool {
                kind == SyntaxKind::$kind
            }

            fn cast(node: SyntaxNode) -> Option<Self> {
                Self::can_cast(node.kind()).then_some(Self(node))
            }

            fn syntax(&self) -> &SyntaxNode {
                &self.0
            }
        }
    };
}

// ---- the root ----

ast_node!(
    /// The root of every tree [`crate::parser::parse`] produces.
    SourceFile,
    SourceFile
);

impl SourceFile {
    /// Every direct child of the root, in source order — one per top-level construct. The same
    /// view [`crate::parser::Parse::top_level`] returns, typed as [`SyntaxNode`]s rather than
    /// cast to any one construct.
    pub fn top_level(&self) -> impl Iterator<Item = SyntaxNode> + '_ {
        self.0.children()
    }

    /// The file's `\version` directive, if it has one — the first one, per real LilyPond's own
    /// convention that a second `\version` is unusual but not a syntax error (verified in
    /// `crate::directives`).
    #[must_use]
    pub fn version(&self) -> Option<VersionDirective> {
        child(&self.0)
    }

    /// Every `\include` directive at the top level, in source order.
    pub fn includes(&self) -> impl Iterator<Item = IncludeDirective> + '_ {
        children(&self.0)
    }

    /// Every top-level `identifier = value` assignment, in source order.
    pub fn assignments(&self) -> impl Iterator<Item = Assignment> + '_ {
        children(&self.0)
    }

    /// Every top-level `\score { … }`, in source order.
    pub fn scores(&self) -> impl Iterator<Item = Score> + '_ {
        children(&self.0)
    }

    /// Every top-level `\book { … }`, in source order.
    pub fn books(&self) -> impl Iterator<Item = Book> + '_ {
        children(&self.0)
    }
}

// ---- directives ----

ast_node!(
    /// `\version "…"`.
    VersionDirective,
    Version
);

impl VersionDirective {
    /// The version string, if the directive is well-formed enough to have one — `None` on a
    /// `\version` with no string literal following it (a recovered, malformed directive).
    #[must_use]
    pub fn version(&self) -> Option<StringLit> {
        child_token(&self.0)
    }
}

ast_node!(
    /// `\include "…"`.
    IncludeDirective,
    IncludeStmt
);

impl IncludeDirective {
    /// The included path, if the directive is well-formed enough to have one. Its
    /// [`StringLit::syntax`] range is precisely the string literal's own range — not the whole
    /// `\include` statement's — which is what `crate::directives::IncludeSite` needs.
    #[must_use]
    pub fn path(&self) -> Option<StringLit> {
        child_token(&self.0)
    }
}

ast_node!(
    /// `\language "…"`. It costs nothing once [`IncludeDirective`]/[`VersionDirective`] exist, and
    /// the semantic model needs it.
    LanguageDirective,
    LanguageStmt
);

impl LanguageDirective {
    /// The language name string, if present.
    #[must_use]
    pub fn language(&self) -> Option<StringLit> {
        child_token(&self.0)
    }
}

// ---- string literals ----

/// A string literal token (`"…"`) anywhere it appears — never wrapped in a dedicated node kind by
/// the parser, so this is an [`AstToken`], not an [`AstNode`]. Deliberately does not cast an
/// unterminated string: every grammar production that attaches a string child checks for
/// [`SyntaxKind::String`] specifically
/// (`crate::parser::structure::Parser::parse_simple_command_string` and its siblings), so an
/// unterminated string never reaches one of these accessors in the first place, and treating it as
/// absent here rather than as a poorly-formed value keeps `Option` meaning the same thing
/// throughout this module: "the construct did not recover enough to have this".
#[derive(Debug, Clone)]
pub struct StringLit(SyntaxToken);

impl AstToken for StringLit {
    fn can_cast(kind: SyntaxKind) -> bool {
        kind == SyntaxKind::String
    }

    fn cast(token: SyntaxToken) -> Option<Self> {
        Self::can_cast(token.kind()).then_some(Self(token))
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.0
    }
}

impl StringLit {
    /// The literal's exact source text, quotes included.
    #[must_use]
    pub fn raw_text(&self) -> &str {
        self.0.text()
    }

    /// The literal's value: quotes stripped, `\"` and `\\` unescaped — every other backslash
    /// sequence kept literally, matching `lilyproject::include::LineScanner`'s own unescaping
    /// exactly (`crates/lilyproject/src/include.rs`'s `step_string_literal`), which is what makes
    /// `crate::directives::scan_directives`' output byte-identical to it.
    #[must_use]
    pub fn value(&self) -> String {
        let raw = self.raw_text();
        let inner = raw
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(raw);
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('"') => out.push('"'),
                    Some('\\') | None => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                }
            } else {
                out.push(ch);
            }
        }
        out
    }
}

// ---- assignment ----

ast_node!(
    /// `identifier = value`, at any scope.
    Assignment,
    Assignment
);

impl Assignment {
    /// The identifier being assigned to: for a dotted path, its first segment.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        token_child_of_kind(&self.0, SyntaxKind::Word)
    }

    /// The right-hand side, which may be a node (music, a markup expression, an embedded Scheme
    /// datum) or a bare token (a string, a number, a word or command-word reference) — see
    /// `crate::parser::structure::Parser::parse_value`'s own documentation for the full set of
    /// shapes; `None` on a malformed assignment with no value at all.
    #[must_use]
    pub fn value(&self) -> Option<SyntaxElement> {
        self.0
            .children_with_tokens()
            .filter(|element| !is_trivia(element.kind()))
            .skip_while(|element| element.as_token().is_none_or(|token| token.text() != "="))
            .nth(1)
    }
}

// ---- structural blocks ----

ast_node!(
    /// `\score { … }`.
    Score,
    ScoreBlock
);

ast_node!(
    /// `\book { … }`.
    Book,
    BookBlock
);

ast_node!(
    /// `\bookpart { … }`.
    BookPart,
    BookPartBlock
);

/// The `\header`/`\layout`/`\paper`/`\midi` body accessors shared by every structural-block
/// container.
macro_rules! structural_body_accessors {
    ($name:ident) => {
        impl $name {
            /// The `\header { … }` nested inside, if any.
            #[must_use]
            pub fn header(&self) -> Option<Header> {
                child(&self.0)
            }

            /// The `\layout { … }` nested inside, if any.
            #[must_use]
            pub fn layout(&self) -> Option<Layout> {
                child(&self.0)
            }

            /// The `\paper { … }` nested inside, if any.
            #[must_use]
            pub fn paper(&self) -> Option<Paper> {
                child(&self.0)
            }

            /// The `\midi { … }` nested inside, if any.
            #[must_use]
            pub fn midi(&self) -> Option<Midi> {
                child(&self.0)
            }
        }
    };
}

structural_body_accessors!(Score);
structural_body_accessors!(Book);
structural_body_accessors!(BookPart);

impl Book {
    /// Every `\score { … }` nested directly inside this book, in source order.
    pub fn scores(&self) -> impl Iterator<Item = Score> + '_ {
        children(&self.0)
    }

    /// Every `\bookpart { … }` nested directly inside this book, in source order.
    pub fn book_parts(&self) -> impl Iterator<Item = BookPart> + '_ {
        children(&self.0)
    }
}

impl BookPart {
    /// Every `\score { … }` nested directly inside this book part, in source order.
    pub fn scores(&self) -> impl Iterator<Item = Score> + '_ {
        children(&self.0)
    }
}

ast_node!(
    /// `\header { name = value … }`.
    Header,
    HeaderBlock
);

ast_node!(
    /// `\layout { … }`.
    Layout,
    LayoutBlock
);

ast_node!(
    /// `\paper { … }`.
    Paper,
    PaperBlock
);

ast_node!(
    /// `\midi { … }`. Alongside `Layout`/`Paper`, since the grammar treats all three identically.
    Midi,
    MidiBlock
);

/// The `identifier = value` field accessor shared by `\header`/`\layout`/`\paper`/`\midi`.
macro_rules! property_fields_accessor {
    ($name:ident) => {
        impl $name {
            /// Every `identifier = value` field in this block's body, in source order.
            pub fn fields(&self) -> impl Iterator<Item = Assignment> + '_ {
                children(&self.0)
            }
        }
    };
}

property_fields_accessor!(Header);
property_fields_accessor!(Layout);
property_fields_accessor!(Paper);
property_fields_accessor!(Midi);

impl Layout {
    /// Every `\context { … }` nested inside this `\layout` block, in source order.
    pub fn contexts(&self) -> impl Iterator<Item = ContextDef> + '_ {
        children(&self.0)
    }
}

impl Midi {
    /// Every `\context { … }` nested inside this `\midi` block, in source order.
    pub fn contexts(&self) -> impl Iterator<Item = ContextDef> + '_ {
        children(&self.0)
    }
}

ast_node!(
    /// `\context { \Voice … }`, nested inside `\layout`/`\midi`, which need it to be useful.
    ContextDef,
    ContextDefBlock
);

ast_node!(
    /// `\with { … }`, modifying a `\new`-created context. Alongside `NewContext`, which needs it to
    /// be useful.
    With,
    WithBlock
);

/// The `identifier = value` field accessor shared by [`ContextDef`] and [`With`], whose bodies are
/// both built by `crate::parser::structure::Parser::parse_context_or_with_body`.
macro_rules! assignment_fields_accessor {
    ($name:ident) => {
        impl $name {
            /// Every `identifier = value` field in this block's body, in source order — the body
            /// may also contain `\override`/`\set`-shaped statements, reachable generically via
            /// [`AstNode::syntax`]`().children()`.
            pub fn assignments(&self) -> impl Iterator<Item = Assignment> + '_ {
                children(&self.0)
            }
        }
    };
}

assignment_fields_accessor!(ContextDef);
assignment_fields_accessor!(With);

// ---- music: sequences ----

ast_node!(
    /// `{ … }` — sequential music.
    SequentialMusic,
    SequentialMusic
);

ast_node!(
    /// `<< … >>` — simultaneous music.
    SimultaneousMusic,
    SimultaneousMusic
);

/// The item/spanner accessors shared by [`SequentialMusic`] and [`SimultaneousMusic`], whose
/// bodies are both flat lists of sibling music items, spanner tokens and postfix events (per
/// `crate::parser::music`'s "flat siblings" design).
macro_rules! sequence_accessors {
    ($name:ident) => {
        impl $name {
            /// Every direct child **node** — a note, chord, nested compound music, a statement, a
            /// known or unknown command — in source order. Spanner tokens and other bare-token
            /// items are skipped; see [`Self::spanners`] and
            /// [`AstNode::syntax`]`().children_with_tokens()` for those.
            pub fn items(&self) -> impl Iterator<Item = SyntaxNode> + '_ {
                self.0.children()
            }

            /// Every spanner token (a slur, phrasing slur, beam or tie mark) among this sequence's
            /// direct children, in source order, individually — never assumed paired.
            pub fn spanners(&self) -> impl Iterator<Item = SpannerToken> + '_ {
                child_tokens(&self.0)
            }
        }
    };
}

sequence_accessors!(SequentialMusic);
sequence_accessors!(SimultaneousMusic);

// ---- music: notes, chords, durations ----

ast_node!(
    /// A note-mode word, its octave marks and its duration — undecomposed, per
    /// `crate::parser::music`'s [`SyntaxKind::NoteEvent`] doc comment: this type does not know
    /// whether it denotes a pitch, a rest or a skip. See [`Rest`] and [`Skip`] for a best-effort,
    /// syntax-only guess at that distinction, and this module's own documentation for why it is
    /// only a guess.
    Note,
    NoteEvent
);

impl Note {
    /// The note-mode word itself — its spelling depends on the active `\language` and, for a rest
    /// or skip, is not a pitch spelling at all; see [`Self::classify`].
    #[must_use]
    pub fn pitch(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// Every octave-mark token (`'` raises, `,` lowers), in source order.
    pub fn octave_marks(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        child_tokens::<OctaveMark>(&self.0).map(|mark| mark.0)
    }

    /// This note's duration, if written explicitly (LilyPond's "repeat the previous duration" rule
    /// is a semantic fact about the *value*, per `crate::parser::music::Parser`'s own
    /// documentation, and is left to [`crate::semantic`]).
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }

    /// A syntax-only best guess at whether this note-mode word denotes a pitch, a rest or a skip.
    /// Recognises exactly the spellings `r`/`R` (rest) and `s`/`S` (skip); anything else is
    /// classified [`NoteKind::Pitch`] even though a genuinely unrecognised word is possible (an
    /// invalid pitch spelling is a semantic error, not a syntax one). [`crate::semantic`]'s
    /// `\language`-aware classification is the authoritative answer; this one exists so a consumer
    /// of this crate alone is not left with nothing.
    #[must_use]
    pub fn classify(&self) -> NoteKind {
        match self.pitch().as_ref().map(SyntaxToken::text) {
            Some("r" | "R") => NoteKind::Rest,
            Some("s" | "S") => NoteKind::Skip,
            Some(_) => NoteKind::Pitch,
            None => NoteKind::Unknown,
        }
    }
}

/// [`Note::classify`]'s syntax-only best guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoteKind {
    /// A word that is not one of the recognised rest/skip spellings.
    Pitch,
    /// Spelled `r` or `R`.
    Rest,
    /// Spelled `s` or `S`.
    Skip,
    /// No note-mode word at all (a malformed, recovered [`SyntaxKind::NoteEvent`]).
    Unknown,
}

/// [`Note`] restricted, syntactically, to the spellings `r`/`R` — see [`Note::classify`]'s
/// documentation for why this is a guess, not a semantic fact.
#[derive(Debug, Clone)]
pub struct Rest(SyntaxNode);

impl AstNode for Rest {
    fn can_cast(kind: SyntaxKind) -> bool {
        kind == SyntaxKind::NoteEvent
    }

    fn cast(syntax_node: SyntaxNode) -> Option<Self> {
        let candidate = Note::cast(syntax_node)?;
        matches!(candidate.classify(), NoteKind::Rest).then_some(Self(candidate.0))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl Rest {
    /// This rest's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }
}

/// [`Note`] restricted, syntactically, to the spellings `s`/`S` — see [`Note::classify`]'s
/// documentation for why this is a guess, not a semantic fact.
#[derive(Debug, Clone)]
pub struct Skip(SyntaxNode);

impl AstNode for Skip {
    fn can_cast(kind: SyntaxKind) -> bool {
        kind == SyntaxKind::NoteEvent
    }

    fn cast(syntax_node: SyntaxNode) -> Option<Self> {
        let candidate = Note::cast(syntax_node)?;
        matches!(candidate.classify(), NoteKind::Skip).then_some(Self(candidate.0))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl Skip {
    /// This skip's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }
}

/// [`Note`] restricted to a [`SyntaxKind::NoteEvent`] whose nearest mode-boundary ancestor is
/// [`SyntaxKind::DrumModeMusic`] — see this module's documentation for why `\drummode` notes are
/// not their own [`SyntaxKind`].
#[derive(Debug, Clone)]
pub struct DrumModeNote(SyntaxNode);

impl AstNode for DrumModeNote {
    fn can_cast(kind: SyntaxKind) -> bool {
        kind == SyntaxKind::NoteEvent
    }

    fn cast(node: SyntaxNode) -> Option<Self> {
        Self::can_cast(node.kind())
            .then(|| nearest_mode_boundary(&node) == Some(SyntaxKind::DrumModeMusic))
            .filter(|in_drum_mode| *in_drum_mode)
            .map(|_| Self(node))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl DrumModeNote {
    /// The drum-name word.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// This drum note's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }
}

/// Walks `node`'s ancestors for the nearest one that establishes a lexical mode
/// (`\drummode`/`\lyricmode`/`\chordmode`/`\figuremode`, or the root if none does), used to tell a
/// `\drummode` note apart from an ordinary one when both share [`SyntaxKind::NoteEvent`].
fn nearest_mode_boundary(node: &SyntaxNode) -> Option<SyntaxKind> {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if matches!(
            ancestor.kind(),
            SyntaxKind::DrumModeMusic
                | SyntaxKind::LyricMusic
                | SyntaxKind::ChordModeMusic
                | SyntaxKind::FigureModeMusic
                | SyntaxKind::SourceFile
        ) {
            return Some(ancestor.kind());
        }
        current = ancestor.parent();
    }
    None
}

/// An octave-mark token (`'` or `,`) — private helper [`AstToken`] behind [`Note::octave_marks`],
/// since callers want the raw [`SyntaxToken`] rather than a dedicated wrapper type.
struct OctaveMark(SyntaxToken);

impl AstToken for OctaveMark {
    fn can_cast(kind: SyntaxKind) -> bool {
        kind == SyntaxKind::Punct
    }

    fn cast(token: SyntaxToken) -> Option<Self> {
        matches!(token.text(), "'" | ",").then_some(Self(token))
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.0
    }
}

ast_node!(
    /// `< … >` with its pitches; the duration and postfix events attach to the chord as a whole.
    Chord,
    ChordEvent
);

impl Chord {
    /// Every pitch in this chord, in source order.
    pub fn pitches(&self) -> impl Iterator<Item = ChordPitch> + '_ {
        children(&self.0)
    }

    /// This chord's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }
}

ast_node!(
    /// One pitch inside a [`Chord`] — a word and its octave marks, never its own duration.
    ChordPitch,
    ChordPitch
);

impl ChordPitch {
    /// The pitch word.
    #[must_use]
    pub fn pitch(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// Every octave-mark token, in source order.
    pub fn octave_marks(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        child_tokens::<OctaveMark>(&self.0).map(|mark| mark.0)
    }

    /// A string/fret number (`<c\3 e\2 g\1>`), if present.
    #[must_use]
    pub fn string_number(&self) -> Option<SyntaxToken> {
        token_child_of_kind(&self.0, SyntaxKind::Shorthand)
    }
}

ast_node!(
    /// A duration: the unsigned/named-long token, augmentation dots, and an optional multiplier
    /// fraction.
    Duration,
    Duration
);

impl Duration {
    /// The base length token — an unsigned integer (`4`, `16`, …) or a named long duration
    /// (`\breve`/`\longa`/`\maxima`).
    #[must_use]
    pub fn length(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// The number of augmentation dots (`.`) written.
    #[must_use]
    pub fn augmentation_dots(&self) -> usize {
        self.0
            .children_with_tokens()
            .filter(|element| element.kind() == SyntaxKind::Punct)
            .filter_map(|element| element.as_token().map(SyntaxToken::text).map(str::to_owned))
            .filter(|text| text == ".")
            .count()
    }

    /// The multiplier's numerator (`*n` or `*n/d`), if present.
    #[must_use]
    pub fn multiplier_numerator(&self) -> Option<SyntaxToken> {
        self.multiplier_tokens().next()
    }

    /// The multiplier's denominator (`*n/d`), if present.
    #[must_use]
    pub fn multiplier_denominator(&self) -> Option<SyntaxToken> {
        self.multiplier_tokens().nth(1)
    }

    /// Every `Unsigned` token that names the multiplier, never the base length token.
    ///
    /// Bug found while implementing `lilyls`'s inlay hints, which were the first caller this crate
    /// has ever had for this method: a numeric base length (`4`, `16`, …) is itself lexed as
    /// [`SyntaxKind::Unsigned`], the same kind the multiplier's numerator and denominator use —
    /// filtering by kind alone, as a first implementation did, therefore matched the base length
    /// too (`c4`'s `4` was returned as its own "multiplier numerator", and `d4*3/2`'s tokens
    /// `[4, 3, 2]` shifted `numerator`/`denominator` off by one, reading `4` and `3` instead of `3`
    /// and `2`). Gating on "only after the `*` punctuation token" fixes both: a duration with no
    /// multiplier at all now correctly yields nothing.
    fn multiplier_tokens(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        let mut after_star = false;
        self.0.children_with_tokens().filter_map(move |element| {
            let token = element.as_token()?.clone();
            if token.kind() == SyntaxKind::Punct && token.text() == "*" {
                after_star = true;
                return None;
            }
            (after_star && token.kind() == SyntaxKind::Unsigned).then_some(token)
        })
    }
}

// ---- postfix events, spanners ----

ast_node!(
    /// A direction-prefixed postfix event: `-`/`^`/`_` followed by an articulation shorthand
    /// character, a bare command word, a string, or a `\markup` expression. A *bare* postfix
    /// command word needing no direction prefix (`\p`, `\f`, an articulation name, …) is
    /// represented identically to a zero-argument [`MusicFunctionCall`], per
    /// `crate::parser::music`'s [`SyntaxKind::ScriptEvent`] doc comment — reachable as that type,
    /// not this one.
    PostfixEvent,
    ScriptEvent
);

impl PostfixEvent {
    /// The direction prefix: `-` (neutral), `^` (up) or `_` (down).
    #[must_use]
    pub fn direction(&self) -> Option<char> {
        self.0
            .first_token()
            .and_then(|token| token.text().chars().next())
    }

    /// The payload following the direction prefix, if any — a [`Markup`] expression, or a bare
    /// token (an articulation shorthand character, a command word, a string, a number).
    #[must_use]
    pub fn payload(&self) -> Option<SyntaxElement> {
        self.0.children_with_tokens().nth(1)
    }
}

/// A spanner token: `(` `)` (slur), `\( \)` (phrasing slur), `[` `]` (beam), or `~` (tie) — a bare
/// token among a music sequence's direct children. Spanners may be unbalanced and are represented
/// as data: each spanner token is reported individually, with no attempt made here to match an
/// opening one to its closing partner (that pairing is a semantic fact the semantic model can get
/// wrong input wrong on, e.g. an unmatched `(`, exactly as easily as it can get right).
#[derive(Debug, Clone)]
pub struct SpannerToken {
    token: SyntaxToken,
    kind: SpannerKind,
    edge: Option<SpannerEdge>,
}

impl AstToken for SpannerToken {
    fn can_cast(kind: SyntaxKind) -> bool {
        matches!(kind, SyntaxKind::Punct | SyntaxKind::Shorthand)
    }

    fn cast(token: SyntaxToken) -> Option<Self> {
        let (kind, edge) = match token.text() {
            "(" => (SpannerKind::Slur, Some(SpannerEdge::Open)),
            ")" => (SpannerKind::Slur, Some(SpannerEdge::Close)),
            "\\(" => (SpannerKind::PhrasingSlur, Some(SpannerEdge::Open)),
            "\\)" => (SpannerKind::PhrasingSlur, Some(SpannerEdge::Close)),
            "[" => (SpannerKind::Beam, Some(SpannerEdge::Open)),
            "]" => (SpannerKind::Beam, Some(SpannerEdge::Close)),
            "~" => (SpannerKind::Tie, None),
            _ => return None,
        };
        Some(Self { token, kind, edge })
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.token
    }
}

impl SpannerToken {
    /// Which kind of spanner this token marks.
    #[must_use]
    pub fn kind(&self) -> SpannerKind {
        self.kind
    }

    /// Whether this token opens or closes its spanner — `None` for a tie, which has no open/close
    /// distinction.
    #[must_use]
    pub fn edge(&self) -> Option<SpannerEdge> {
        self.edge
    }
}

/// [`SpannerToken::kind`]'s classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpannerKind {
    /// `(` … `)`.
    Slur,
    /// `\(` … `\)`.
    PhrasingSlur,
    /// `[` … `]`.
    Beam,
    /// `~`.
    Tie,
}

/// [`SpannerToken::edge`]'s classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpannerEdge {
    /// The opening mark.
    Open,
    /// The closing mark.
    Close,
}

// ---- repeats, tuplets, \new/\context ----

ast_node!(
    /// `\repeat volta|unfold|percent|tremolo N { … }`.
    Repeat,
    RepeatExpr
);

impl Repeat {
    /// The repeat kind word: `volta`, `unfold`, `percent` or `tremolo`.
    #[must_use]
    pub fn repeat_type(&self) -> Option<SyntaxToken> {
        token_child_of_kind(&self.0, SyntaxKind::Word)
    }

    /// The repeat count.
    #[must_use]
    pub fn count(&self) -> Option<SyntaxToken> {
        token_child_of_kind(&self.0, SyntaxKind::Unsigned)
    }

    /// The repeated body.
    #[must_use]
    pub fn body(&self) -> Option<SyntaxElement> {
        self.0.children_with_tokens().find(is_repeat_body_candidate)
    }

    /// The `\alternative { … }` following the body, if present.
    #[must_use]
    pub fn alternative(&self) -> Option<Alternative> {
        child(&self.0)
    }
}

/// Whether `element` is plausibly [`Repeat`]'s repeated body rather than its leading `\repeat`,
/// `volta`/count tokens, or a trailing `\alternative`.
fn is_repeat_body_candidate(element: &SyntaxElement) -> bool {
    if is_trivia(element.kind()) {
        return false;
    }
    match element {
        SyntaxElement::Node(node) => node.kind() != SyntaxKind::AlternativeExpr,
        SyntaxElement::Token(token) => !matches!(
            token.kind(),
            SyntaxKind::Word | SyntaxKind::Unsigned | SyntaxKind::CommandWord
        ),
    }
}

ast_node!(
    /// `\alternative { { … } { … } }`.
    Alternative,
    AlternativeExpr
);

impl Alternative {
    /// Every `{ … }` arm, in source order.
    pub fn arms(&self) -> impl Iterator<Item = SequentialMusic> + '_ {
        children(&self.0)
    }
}

ast_node!(
    /// `\tuplet n/m { … }` or `\times n/m { … }`.
    Tuplet,
    TupletExpr
);

impl Tuplet {
    /// The numerator (or `\times`'s single fraction numerator).
    #[must_use]
    pub fn numerator(&self) -> Option<SyntaxToken> {
        self.unsigned_tokens().next()
    }

    /// The denominator.
    #[must_use]
    pub fn denominator(&self) -> Option<SyntaxToken> {
        self.unsigned_tokens().nth(1)
    }

    fn unsigned_tokens(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        self.0
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Unsigned)
    }

    /// The tupletted music.
    #[must_use]
    pub fn music(&self) -> Option<SyntaxNode> {
        self.0.children().last()
    }
}

ast_node!(
    /// `\new Context [= "name"] [\with { … }] music` or the `\context` equivalent. The parser gives
    /// it its own [`SyntaxKind::NewContextExpr`] rather than treating it as a `MusicFunctionCall`;
    /// exposed as its own type since it has real structure.
    NewContext,
    NewContextExpr
);

impl NewContext {
    /// The context type word (`Staff`, `Voice`, …).
    #[must_use]
    pub fn context_type(&self) -> Option<SyntaxToken> {
        token_child_of_kind(&self.0, SyntaxKind::Word)
    }

    /// The context's name, if given with `= "name"`.
    #[must_use]
    pub fn name(&self) -> Option<StringLit> {
        child_token(&self.0)
    }

    /// The `\with { … }` block, if present.
    #[must_use]
    pub fn with_block(&self) -> Option<With> {
        child(&self.0)
    }

    /// The context's music.
    #[must_use]
    pub fn music(&self) -> Option<SyntaxNode> {
        self.0.children().last()
    }
}

// ---- \override / \set / \unset / \revert / \tweak / \once ----

ast_node!(
    /// `Grob.property` or `Context.nested.path` — a dotted chain of words. Exposed because
    /// `OverrideStmt`/`SetStmt`/`UnsetStmt`/`RevertStmt`/`TweakStmt` need it to be useful.
    PropertyPath,
    PropertyPath
);

impl PropertyPath {
    /// Every segment of the dotted chain, in source order.
    pub fn segments(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        self.0
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Word)
    }
}

ast_node!(
    /// `\override PropertyPath = value`. Alongside `PropertyPath`, since it costs nothing more once
    /// that exists.
    OverrideStmt,
    OverrideStmt
);

ast_node!(
    /// `\set PropertyPath = value`.
    SetStmt,
    SetStmt
);

ast_node!(
    /// `\unset PropertyPath`.
    UnsetStmt,
    UnsetStmt
);

ast_node!(
    /// `\revert PropertyPath`.
    RevertStmt,
    RevertStmt
);

ast_node!(
    /// `\tweak property value`, immediately preceding the event it modifies.
    TweakStmt,
    TweakStmt
);

/// The [`PropertyPath`]/value accessors shared by [`OverrideStmt`], [`SetStmt`], [`UnsetStmt`],
/// [`RevertStmt`] and [`TweakStmt`].
macro_rules! property_stmt_accessors {
    ($name:ident) => {
        impl $name {
            /// The property path this statement names.
            #[must_use]
            pub fn path(&self) -> Option<PropertyPath> {
                child(&self.0)
            }
        }
    };
}

property_stmt_accessors!(OverrideStmt);
property_stmt_accessors!(SetStmt);
property_stmt_accessors!(UnsetStmt);
property_stmt_accessors!(RevertStmt);
property_stmt_accessors!(TweakStmt);

impl OverrideStmt {
    /// The value assigned, if the statement is well-formed enough to have one.
    #[must_use]
    pub fn value(&self) -> Option<SyntaxElement> {
        self.0.children_with_tokens().last()
    }
}

impl SetStmt {
    /// The value assigned, if the statement is well-formed enough to have one.
    #[must_use]
    pub fn value(&self) -> Option<SyntaxElement> {
        self.0.children_with_tokens().last()
    }
}

impl TweakStmt {
    /// The value, if the statement is well-formed enough to have one.
    #[must_use]
    pub fn value(&self) -> Option<SyntaxElement> {
        self.0.children_with_tokens().last()
    }
}

ast_node!(
    /// `\once` prefixing an [`OverrideStmt`] or [`SetStmt`].
    OnceModifier,
    OnceModifier
);

impl OnceModifier {
    /// The statement `\once` modifies — an `\override`, a `\set`, another statement or a command —
    /// if one stands inside it.
    #[must_use]
    pub fn statement(&self) -> Option<SyntaxNode> {
        self.0.children().next()
    }
}

// ---- markup ----

ast_node!(
    /// `\markup …` or `\markuplist …`.
    Markup,
    MarkupExpr
);

impl Markup {
    /// The markup content following the command word.
    #[must_use]
    pub fn content(&self) -> Option<SyntaxElement> {
        self.0
            .children_with_tokens()
            .filter(|element| !is_trivia(element.kind()))
            .nth(1)
    }
}

ast_node!(
    /// One markup command application, its arity resolved via
    /// `crate::parser::markup::Parser::markup_arity` or the honest zero-argument fallback.
    MarkupCommandCall,
    MarkupCommandCall
);

impl MarkupCommandCall {
    /// The command word.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// This command's arguments, in source order — as many as
    /// `crate::parser::markup::Parser::markup_arity` resolved for this command's name.
    pub fn arguments(&self) -> impl Iterator<Item = SyntaxElement> + '_ {
        self.0
            .children_with_tokens()
            .filter(|element| !is_trivia(element.kind()))
            .skip(1)
    }
}

ast_node!(
    /// `{ … }` inside markup — a list of markup expressions.
    MarkupList,
    MarkupList
);

impl MarkupList {
    /// Every markup expression in the list, in source order — the delimiting `{`/`}` and any
    /// interspersed trivia are excluded.
    pub fn items(&self) -> impl Iterator<Item = SyntaxElement> + '_ {
        braced_body(&self.0)
    }
}

// ---- lyric mode ----

ast_node!(
    /// `\lyricmode { … }`, `\addlyrics { … }`, or a `\lyricsto "…" { … }` body.
    LyricMusic,
    LyricMusic
);

impl LyricMusic {
    /// The `\lyricsto` context-name argument, if this is a `\lyricsto` body — looked up only
    /// among the children preceding the body's opening `{`, so a plain quoted syllable that is
    /// this block's *first body item* (`\lyricmode { "la" "la" }`) is never mistaken for it.
    #[must_use]
    pub fn context_name(&self) -> Option<StringLit> {
        self.0
            .children_with_tokens()
            .take_while(|element| element.kind() != SyntaxKind::LBrace)
            .find_map(|element| element.as_token().cloned().and_then(StringLit::cast))
    }

    /// Every direct child, node or token, of this block's body, in source order — a mix of
    /// [`LyricItem`]s (a quoted syllable, a lone number, a hyphen, an extender), bare-word
    /// syllables (which surface as [`Note`], per this module's documentation), and any nested
    /// construct (`\set`, `\markup`, …) the lyric grammar falls through to
    /// `crate::parser::Parser::parse_music_item` for. Excludes the delimiting `{`/`}`, any
    /// `\lyricsto` context-name string, and interspersed trivia.
    pub fn items(&self) -> impl Iterator<Item = SyntaxElement> + '_ {
        braced_body(&self.0)
    }

    /// Every [`LyricItem`] among this block's direct children, in source order — excludes
    /// bare-word syllables; see [`Self::items`].
    pub fn lyric_items(&self) -> impl Iterator<Item = LyricItem> + '_ {
        self.items()
            .filter_map(|element| element.as_token().cloned())
            .filter_map(LyricItem::cast)
    }
}

/// A lyric-mode item that is a bare token rather than a note-shaped word: a quoted syllable, a
/// lone number, a hyphen (`--`) or an extender (`__`). A bare-word syllable is not one of these —
/// it is lexically indistinguishable from a note and surfaces as [`Note`]; see this module's own
/// documentation.
#[derive(Debug, Clone)]
pub struct LyricItem {
    token: SyntaxToken,
    kind: LyricItemKind,
}

impl AstToken for LyricItem {
    fn can_cast(kind: SyntaxKind) -> bool {
        matches!(
            kind,
            SyntaxKind::String
                | SyntaxKind::Unsigned
                | SyntaxKind::DoubleHyphen
                | SyntaxKind::DoubleUnderscore
        )
    }

    fn cast(token: SyntaxToken) -> Option<Self> {
        let kind = match token.kind() {
            SyntaxKind::String => LyricItemKind::Syllable,
            SyntaxKind::Unsigned => LyricItemKind::Number,
            SyntaxKind::DoubleHyphen => LyricItemKind::Hyphen,
            SyntaxKind::DoubleUnderscore => LyricItemKind::Extender,
            _ => return None,
        };
        Some(Self { token, kind })
    }

    fn syntax(&self) -> &SyntaxToken {
        &self.token
    }
}

impl LyricItem {
    /// Which shape of lyric item this is.
    #[must_use]
    pub fn kind(&self) -> LyricItemKind {
        self.kind
    }
}

/// [`LyricItem::kind`]'s classification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LyricItemKind {
    /// A quoted syllable (`"like this"`).
    Syllable,
    /// A lone number, e.g. a verse number.
    Number,
    /// `--`, a syllable hyphen.
    Hyphen,
    /// `__`, a melisma extender.
    Extender,
}

// ---- chord mode ----

ast_node!(
    /// One chord in chord mode: root, octave marks, duration, colon-introduced modifiers, and an
    /// optional `/bass`.
    ChordModeChord,
    ChordModeNote
);

impl ChordModeChord {
    /// The chord's root pitch word.
    #[must_use]
    pub fn root(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// Every octave-mark token, in source order.
    pub fn octave_marks(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        child_tokens::<OctaveMark>(&self.0).map(|mark| mark.0)
    }

    /// This chord's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }

    /// Every modifier token in the colon-introduced, dot-separated chain (`:m7.9`), in source
    /// order.
    pub fn modifiers(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        self.0
            .children_with_tokens()
            .skip(1) // the root pitch itself, always the first child
            .take_while(|element| !is_bass_slash(element))
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| matches!(token.kind(), SyntaxKind::Word | SyntaxKind::Unsigned))
    }

    /// The `/bass` note, if present.
    #[must_use]
    pub fn bass(&self) -> Option<SyntaxToken> {
        let mut after_slash = self
            .0
            .children_with_tokens()
            .skip_while(|element| !is_bass_slash(element));
        after_slash.next()?; // the '/' itself
        after_slash
            .find_map(|element| element.as_token().cloned())
            .filter(|token| token.kind() == SyntaxKind::Word)
    }
}

/// Whether `element` is the `/` token introducing [`ChordModeChord`]'s bass note.
fn is_bass_slash(element: &SyntaxElement) -> bool {
    element
        .as_token()
        .is_some_and(|token| token.kind() == SyntaxKind::Punct && token.text() == "/")
}

// ---- figure mode ----

ast_node!(
    /// One `< … >` figured-bass group.
    FigureModeGroup,
    FigureGroup
);

impl FigureModeGroup {
    /// Every entry token inside the group (a number, an accidental marker, `/`, or `_`), in
    /// source order.
    pub fn entries(&self) -> impl Iterator<Item = SyntaxToken> + '_ {
        self.0
            .children_with_tokens()
            .filter_map(|element| element.as_token().cloned())
            .filter(|token| {
                token.kind() == SyntaxKind::Unsigned
                    || (token.kind() == SyntaxKind::Punct
                        && matches!(token.text(), "_" | "+" | "-" | "!" | "/"))
            })
    }

    /// This group's duration, if written explicitly.
    #[must_use]
    pub fn duration(&self) -> Option<Duration> {
        child(&self.0)
    }
}

// ---- drum mode ----

ast_node!(
    /// `\drummode { … }`.
    DrumModeMusic,
    DrumModeMusic
);

impl DrumModeMusic {
    /// Every drum note in this block's body, in source order — see [`DrumModeNote`]'s
    /// documentation for why it shares a [`SyntaxKind`] with [`Note`].
    pub fn notes(&self) -> impl Iterator<Item = DrumModeNote> + '_ {
        children(&self.0)
    }
}

// ---- music function calls ----

ast_node!(
    /// A generic backslash-command-shaped music construct — `\clef`, `\key`, `\time`, `\tempo`,
    /// `\relative`, `\absolute`, the grace-note family, `\afterGrace`, and every unrecognised
    /// command via the honest, arity-free fallback.
    MusicFunctionCall,
    MusicFunctionCall
);

impl MusicFunctionCall {
    /// The command word.
    #[must_use]
    pub fn name(&self) -> Option<SyntaxToken> {
        self.0.first_token()
    }

    /// The byte range covered by this call's arguments — everything after the command word — or
    /// `None` for a call with no arguments at all. The parser's own arity handling for this
    /// construct is provisional (`crate::parser::music`'s [`SyntaxKind::MusicFunctionCall`] doc
    /// comment), so this is a span, not an itemised argument list: a consumer that needs to know
    /// *what* the arguments are walks [`AstNode::syntax`]`().children_with_tokens()` directly.
    #[must_use]
    pub fn argument_span(&self) -> Option<TextRange> {
        let name = self.name()?;
        let node_range = self.0.text_range();
        let name_end = name.text_range().end();
        (name_end < node_range.end())
            .then(|| TextRange::new(name_end, node_range.end()).unwrap_or(node_range))
    }

    /// This call's arguments, in source order, trivia filtered out — the itemised counterpart to
    /// [`Self::argument_span`], mirroring [`MarkupCommandCall::arguments`] exactly. Added for
    /// `lilyls`'s signature help, which needs to know not just *where* the arguments are but which
    /// one the cursor is currently inside.
    pub fn arguments(&self) -> impl Iterator<Item = SyntaxElement> + '_ {
        self.0
            .children_with_tokens()
            .filter(|element| !is_trivia(element.kind()))
            .skip(1)
    }
}

// ---- embedded Scheme ----

ast_node!(
    /// An embedded Scheme region — `#( … )`, `$( … )`, a bare `#`/`$`-prefixed atom, or a
    /// `#{ … #}` sandwich — kept opaque per ADR-0002: this crate parses only far enough to find
    /// its end, never Scheme's own grammar, so there is nothing more to expose here than the
    /// region's own text (via [`AstNode::syntax`]`().text()`).
    SchemeExpr,
    SchemeExpr
);
