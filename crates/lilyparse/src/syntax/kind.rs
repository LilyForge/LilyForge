// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SyntaxKind`]: the one vocabulary every layer of `lilyparse` — and every consumer of it —
//! speaks.
//!
//! **Owns**: [`SyntaxKind`], the flat, rowan-style enum tagging every node and token in the
//! green/red tree.
//!
//! # Hand-written, not generated
//!
//! This crate hand-writes it: the token-level vocabulary is finite, settled by
//! `docs/LILYPOND-GRAMMAR.md`, and does not change (the parser only ever *adds* node-level variants
//! for real grammar productions — never removes or renames a token-level one, per this file's own
//! doc comment above every variant). A generator earns its cost on a vocabulary that keeps
//! changing; this one does not, and a generator would be one more thing to keep synchronised with
//! `docs/LILYPOND-GRAMMAR.md` for a one-time win. Kept in lockstep with that document **by
//! convention**, checked by [`crate::lexer`]'s cross-mode transition-matrix test, which fails the
//! moment the lexer's actual behaviour disagrees with the grammar document.
//!
//! Every token-level variant here mirrors a [`crate::lexer::TokenKind`] variant 1:1 (see
//! [`From<TokenKind>`](SyntaxKind#impl-From<TokenKind>-for-SyntaxKind)); consult that type's
//! documentation for what each one means; this file does not repeat it.

use crate::lexer::TokenKind;

/// Every node and token kind in the tree, in one flat, `Copy`, `u16`-sized enum — rowan's
/// convention, and the type `SyntaxNode`, the AST layer, and the formatter all match on.
///
/// Neither this type nor [`crate::syntax::green::GreenNode`] leaks a private representation:
/// `to_u16`/`from_u16` are the only conversions, and both are total (`from_u16` returns `None`
/// for a value that names no variant, never panics or guesses).
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SyntaxKind {
    // ---- Token-level: mirrors `TokenKind` 1:1. See that type's documentation. ----
    /// See [`TokenKind::Whitespace`].
    Whitespace,
    /// See [`TokenKind::LineComment`].
    LineComment,
    /// See [`TokenKind::BlockComment`].
    BlockComment,
    /// See [`TokenKind::UnterminatedBlockComment`].
    UnterminatedBlockComment,
    /// See [`TokenKind::SchemeLineComment`].
    SchemeLineComment,
    /// See [`TokenKind::SchemeBlockComment`].
    SchemeBlockComment,
    /// See [`TokenKind::UnterminatedSchemeBlockComment`].
    UnterminatedSchemeBlockComment,
    /// See [`TokenKind::SchemeDatumComment`].
    SchemeDatumComment,
    /// See [`TokenKind::Bom`].
    Bom,
    /// See [`TokenKind::Word`].
    Word,
    /// See [`TokenKind::CommandWord`].
    CommandWord,
    /// See [`TokenKind::Shorthand`].
    Shorthand,
    /// See [`TokenKind::Unsigned`].
    Unsigned,
    /// See [`TokenKind::String`].
    String,
    /// See [`TokenKind::UnterminatedString`].
    UnterminatedString,
    /// See [`TokenKind::LBrace`].
    LBrace,
    /// See [`TokenKind::RBrace`].
    RBrace,
    /// See [`TokenKind::LDoubleAngle`].
    LDoubleAngle,
    /// See [`TokenKind::RDoubleAngle`].
    RDoubleAngle,
    /// See [`TokenKind::DoubleHyphen`].
    DoubleHyphen,
    /// See [`TokenKind::DoubleUnderscore`].
    DoubleUnderscore,
    /// See [`TokenKind::VoiceSeparator`].
    VoiceSeparator,
    /// See [`TokenKind::Punct`].
    Punct,
    /// See [`TokenKind::SchemeOpenList`].
    SchemeOpenList,
    /// See [`TokenKind::SchemeOpenAtom`].
    SchemeOpenAtom,
    /// See [`TokenKind::SchemeSandwichOpen`].
    SchemeSandwichOpen,
    /// See [`TokenKind::SchemeSandwichClose`].
    SchemeSandwichClose,
    /// See [`TokenKind::UnrecognizedSchemeExtendedSymbol`].
    UnrecognizedSchemeExtendedSymbol,
    /// See [`TokenKind::SchemeLParen`].
    SchemeLParen,
    /// See [`TokenKind::SchemeRParen`].
    SchemeRParen,
    /// See [`TokenKind::SchemeVectorOpen`].
    SchemeVectorOpen,
    /// See [`TokenKind::SchemeQuote`].
    SchemeQuote,
    /// See [`TokenKind::SchemeQuasiquote`].
    SchemeQuasiquote,
    /// See [`TokenKind::SchemeUnquote`].
    SchemeUnquote,
    /// See [`TokenKind::SchemeUnquoteSplicing`].
    SchemeUnquoteSplicing,
    /// See [`TokenKind::SchemeBool`].
    SchemeBool,
    /// See [`TokenKind::SchemeChar`].
    SchemeChar,
    /// See [`TokenKind::SchemeString`].
    SchemeString,
    /// See [`TokenKind::UnterminatedSchemeString`].
    UnterminatedSchemeString,
    /// See [`TokenKind::SchemeAtom`].
    SchemeAtom,
    /// See [`TokenKind::Error`].
    Error,

    // ---- Node-level. The parser adds more; it never removes or renames a token-level variant
    // above this line. ----
    /// The root of the tree `crate::parser::parse` builds. Historically also the root the retired
    /// flat-tokenizer harness produced (see `crate::parser`'s module documentation for why one real
    /// parser replaces it rather than the two coexisting).
    SourceFile,

    // ---- Node-level: the parser's recursive-descent parser (`crate::parser`). Every variant
    // below is documented in the module that builds it; this file is the flat enum, not a second
    // copy of each production's grammar. ----
    /// A single bad or misplaced token (or the smallest span recovery could isolate), wrapped
    /// during error recovery rather than left to desynchronise the surrounding construct.
    /// `crate::parser::recovery`.
    ErrorNode,
    /// `\version "…"`. `crate::parser::structure`.
    Version,
    /// `\include "…"`. `crate::parser::structure`.
    IncludeStmt,
    /// `\language "…"`. `crate::parser::structure`.
    LanguageStmt,
    /// `identifier = value`, at any scope. `crate::parser::structure`.
    Assignment,
    /// `\score { … }`. `crate::parser::structure`.
    ScoreBlock,
    /// `\book { … }`. `crate::parser::structure`.
    BookBlock,
    /// `\bookpart { … }`. `crate::parser::structure`.
    BookPartBlock,
    /// `\header { … }`. `crate::parser::structure`.
    HeaderBlock,
    /// `\layout { … }`. `crate::parser::structure`.
    LayoutBlock,
    /// `\paper { … }`. `crate::parser::structure`.
    PaperBlock,
    /// `\midi { … }`. `crate::parser::structure`.
    MidiBlock,
    /// `\context { \Voice … }`, nested inside `\layout`/`\midi`. `crate::parser::structure`.
    ContextDefBlock,
    /// `\with { … }`, modifying a `\new`-created context at creation time.
    /// `crate::parser::structure`.
    WithBlock,
    /// `{ … }` — sequential music. `crate::parser::music`.
    SequentialMusic,
    /// `<< … >>` — simultaneous music. `crate::parser::music`.
    SimultaneousMusic,
    /// A note-mode word, its octave marks and its duration, undecomposed per finding 5 — this
    /// crate does not know whether the word denotes a pitch, a rest, or a skip. `crate::parser::music`.
    NoteEvent,
    /// `< … >` with its pitches; the duration and postfix events attach to the chord as a whole.
    /// `crate::parser::music`.
    ChordEvent,
    /// One pitch inside a [`SyntaxKind::ChordEvent`] — a word and its octave marks, never its own
    /// duration. `crate::parser::music`.
    ChordPitch,
    /// A duration: the unsigned/named-long token, augmentation dots, and an optional multiplier
    /// fraction. `crate::parser::music`.
    Duration,
    /// A direction-prefixed postfix event (an articulation shorthand, a slur/spanner-with-
    /// direction, or a markup attached with `^`/`_`/`-`), a sibling of the note it attaches to,
    /// never nested inside it. `crate::parser::music`.
    ///
    /// A *bare* command-word postfix needing no direction prefix (`\p`, `\f`, `\<`, `\!`, a
    /// fingering, an articulation name, …) is **not** a distinct kind: this crate has no built-in
    /// table of dynamic or articulation command names (that table, like every other
    /// installation-specific one, is the builtin database's extraction, never hand-transcribed
    /// here), so a bare postfix command word is lexically indistinguishable from an ordinary
    /// [`SyntaxKind::MusicFunctionCall`] with zero arguments — and is represented as exactly that.
    ScriptEvent,
    /// `\repeat volta|unfold|percent|tremolo N { … }`. `crate::parser::music`.
    RepeatExpr,
    /// `\alternative { { … } { … } }`. `crate::parser::music`.
    AlternativeExpr,
    /// `\tuplet n/m { … }` or `\times n/m { … }`. `crate::parser::music`.
    TupletExpr,
    /// `\new Context [= "name"] [\with { … }] music` or the `\context` equivalent.
    /// `crate::parser::music`.
    NewContextExpr,
    /// A generic backslash-command-shaped music construct: `\clef`, `\key`, `\time`, `\tempo`,
    /// `\relative`, `\absolute`, `\grace`/`\acciaccatura`/`\appoggiatura`, `\afterGrace`, and every
    /// unrecognised command via the honest, arity-free fallback (`docs/LILYPOND-GRAMMAR.md` §7).
    /// The leading [`crate::lexer::TokenKind::CommandWord`] child's text is what a consumer matches
    /// on; this one kind covers every shape rather than one variant per command, which would grow
    /// without bound with the builtin database's real signature tables. `crate::parser::music`.
    MusicFunctionCall,
    /// `\override PropertyPath = value`. `crate::parser::music`.
    OverrideStmt,
    /// `\set PropertyPath = value`. `crate::parser::music`.
    SetStmt,
    /// `\unset PropertyPath`. `crate::parser::music`.
    UnsetStmt,
    /// `\revert PropertyPath`. `crate::parser::music`.
    RevertStmt,
    /// `\tweak property value`, immediately preceding the event it modifies.
    /// `crate::parser::music`.
    TweakStmt,
    /// `\once` prefixing an [`SyntaxKind::OverrideStmt`] or [`SyntaxKind::SetStmt`].
    /// `crate::parser::music`.
    OnceModifier,
    /// `Grob.property` or `Context.nested.path` — a dotted chain of words used by
    /// override/set/unset/revert/tweak. `crate::parser::music`.
    PropertyPath,
    /// `\markup …` or `\markuplist …`. `crate::parser::markup`.
    MarkupExpr,
    /// One markup command application, its arity resolved via
    /// `crate::parser::markup::Parser::markup_arity` or the honest zero-argument fallback.
    /// `crate::parser::markup`.
    MarkupCommandCall,
    /// `{ … }` inside markup — a list of markup expressions. `crate::parser::markup`.
    MarkupList,
    /// The `{ … }` a `\score` markup command takes: a score block that is printed as markup and is
    /// not one of the file's own scores. `crate::parser::markup`.
    MarkupScoreBlock,
    /// `\lyricmode { … }`, `\addlyrics { … }`, or a `\lyricsto "…" { … }` body.
    /// `crate::parser::modes`.
    LyricMusic,
    /// `\chordmode { … }` / `\chords { … }`. `crate::parser::modes`.
    ChordModeMusic,
    /// One chord in chord mode: root, octave marks, duration, colon-introduced modifiers, and an
    /// optional `/bass`. `crate::parser::modes`.
    ChordModeNote,
    /// `\figuremode { … }` / `\figures { … }`. `crate::parser::modes`.
    FigureModeMusic,
    /// One `< … >` figured-bass group. `crate::parser::modes`.
    FigureGroup,
    /// `\drummode { … }`. `crate::parser::modes`.
    DrumModeMusic,
    /// An embedded Scheme region — `#( … )`, `$( … )`, a bare `#`/`$`-prefixed atom, or a
    /// `#{ … #}` sandwich — parsed only far enough to find its end (ADR-0002) and kept as one
    /// opaque node so it round-trips without this crate parsing Scheme's own grammar.
    /// `crate::parser::modes`.
    SchemeExpr,
}

/// Every [`SyntaxKind`] variant, in declaration order — which is also numeric order, since the
/// enum's discriminants are the default, sequential `#[repr(u16)]` assignment. [`SyntaxKind::ALL`]
/// and this order are kept in sync by `crate::syntax::kind::tests::to_u16_matches_declaration_order`.
const ALL: &[SyntaxKind] = &[
    SyntaxKind::Whitespace,
    SyntaxKind::LineComment,
    SyntaxKind::BlockComment,
    SyntaxKind::UnterminatedBlockComment,
    SyntaxKind::SchemeLineComment,
    SyntaxKind::SchemeBlockComment,
    SyntaxKind::UnterminatedSchemeBlockComment,
    SyntaxKind::SchemeDatumComment,
    SyntaxKind::Bom,
    SyntaxKind::Word,
    SyntaxKind::CommandWord,
    SyntaxKind::Shorthand,
    SyntaxKind::Unsigned,
    SyntaxKind::String,
    SyntaxKind::UnterminatedString,
    SyntaxKind::LBrace,
    SyntaxKind::RBrace,
    SyntaxKind::LDoubleAngle,
    SyntaxKind::RDoubleAngle,
    SyntaxKind::DoubleHyphen,
    SyntaxKind::DoubleUnderscore,
    SyntaxKind::VoiceSeparator,
    SyntaxKind::Punct,
    SyntaxKind::SchemeOpenList,
    SyntaxKind::SchemeOpenAtom,
    SyntaxKind::SchemeSandwichOpen,
    SyntaxKind::SchemeSandwichClose,
    SyntaxKind::UnrecognizedSchemeExtendedSymbol,
    SyntaxKind::SchemeLParen,
    SyntaxKind::SchemeRParen,
    SyntaxKind::SchemeVectorOpen,
    SyntaxKind::SchemeQuote,
    SyntaxKind::SchemeQuasiquote,
    SyntaxKind::SchemeUnquote,
    SyntaxKind::SchemeUnquoteSplicing,
    SyntaxKind::SchemeBool,
    SyntaxKind::SchemeChar,
    SyntaxKind::SchemeString,
    SyntaxKind::UnterminatedSchemeString,
    SyntaxKind::SchemeAtom,
    SyntaxKind::Error,
    SyntaxKind::SourceFile,
    SyntaxKind::ErrorNode,
    SyntaxKind::Version,
    SyntaxKind::IncludeStmt,
    SyntaxKind::LanguageStmt,
    SyntaxKind::Assignment,
    SyntaxKind::ScoreBlock,
    SyntaxKind::BookBlock,
    SyntaxKind::BookPartBlock,
    SyntaxKind::HeaderBlock,
    SyntaxKind::LayoutBlock,
    SyntaxKind::PaperBlock,
    SyntaxKind::MidiBlock,
    SyntaxKind::ContextDefBlock,
    SyntaxKind::WithBlock,
    SyntaxKind::SequentialMusic,
    SyntaxKind::SimultaneousMusic,
    SyntaxKind::NoteEvent,
    SyntaxKind::ChordEvent,
    SyntaxKind::ChordPitch,
    SyntaxKind::Duration,
    SyntaxKind::ScriptEvent,
    SyntaxKind::RepeatExpr,
    SyntaxKind::AlternativeExpr,
    SyntaxKind::TupletExpr,
    SyntaxKind::NewContextExpr,
    SyntaxKind::MusicFunctionCall,
    SyntaxKind::OverrideStmt,
    SyntaxKind::SetStmt,
    SyntaxKind::UnsetStmt,
    SyntaxKind::RevertStmt,
    SyntaxKind::TweakStmt,
    SyntaxKind::OnceModifier,
    SyntaxKind::PropertyPath,
    SyntaxKind::MarkupExpr,
    SyntaxKind::MarkupCommandCall,
    SyntaxKind::MarkupList,
    SyntaxKind::MarkupScoreBlock,
    SyntaxKind::LyricMusic,
    SyntaxKind::ChordModeMusic,
    SyntaxKind::ChordModeNote,
    SyntaxKind::FigureModeMusic,
    SyntaxKind::FigureGroup,
    SyntaxKind::DrumModeMusic,
    SyntaxKind::SchemeExpr,
];

impl SyntaxKind {
    /// This kind's `u16` representation.
    #[must_use]
    pub const fn to_u16(self) -> u16 {
        self as u16
    }

    /// The kind `raw` represents, or `None` if it names no variant.
    #[must_use]
    pub fn from_u16(raw: u16) -> Option<Self> {
        ALL.get(raw as usize).copied()
    }
}

impl From<SyntaxKind> for u16 {
    fn from(kind: SyntaxKind) -> Self {
        kind.to_u16()
    }
}

/// Maps a lexer-level [`TokenKind`] onto the tree-level [`SyntaxKind`] that represents it — the
/// seam `crate::parser` uses to feed lexer
/// output into [`crate::syntax::builder::TreeBuilder`].
impl From<TokenKind> for SyntaxKind {
    fn from(kind: TokenKind) -> Self {
        match kind {
            TokenKind::Whitespace => Self::Whitespace,
            TokenKind::LineComment => Self::LineComment,
            TokenKind::BlockComment => Self::BlockComment,
            TokenKind::UnterminatedBlockComment => Self::UnterminatedBlockComment,
            TokenKind::SchemeLineComment => Self::SchemeLineComment,
            TokenKind::SchemeBlockComment => Self::SchemeBlockComment,
            TokenKind::UnterminatedSchemeBlockComment => Self::UnterminatedSchemeBlockComment,
            TokenKind::SchemeDatumComment => Self::SchemeDatumComment,
            TokenKind::Bom => Self::Bom,
            TokenKind::Word => Self::Word,
            TokenKind::CommandWord => Self::CommandWord,
            TokenKind::Shorthand => Self::Shorthand,
            TokenKind::Unsigned => Self::Unsigned,
            TokenKind::String => Self::String,
            TokenKind::UnterminatedString => Self::UnterminatedString,
            TokenKind::LBrace => Self::LBrace,
            TokenKind::RBrace => Self::RBrace,
            TokenKind::LDoubleAngle => Self::LDoubleAngle,
            TokenKind::RDoubleAngle => Self::RDoubleAngle,
            TokenKind::DoubleHyphen => Self::DoubleHyphen,
            TokenKind::DoubleUnderscore => Self::DoubleUnderscore,
            TokenKind::VoiceSeparator => Self::VoiceSeparator,
            TokenKind::Punct => Self::Punct,
            TokenKind::SchemeOpenList => Self::SchemeOpenList,
            TokenKind::SchemeOpenAtom => Self::SchemeOpenAtom,
            TokenKind::SchemeSandwichOpen => Self::SchemeSandwichOpen,
            TokenKind::SchemeSandwichClose => Self::SchemeSandwichClose,
            TokenKind::UnrecognizedSchemeExtendedSymbol => Self::UnrecognizedSchemeExtendedSymbol,
            TokenKind::SchemeLParen => Self::SchemeLParen,
            TokenKind::SchemeRParen => Self::SchemeRParen,
            TokenKind::SchemeVectorOpen => Self::SchemeVectorOpen,
            TokenKind::SchemeQuote => Self::SchemeQuote,
            TokenKind::SchemeQuasiquote => Self::SchemeQuasiquote,
            TokenKind::SchemeUnquote => Self::SchemeUnquote,
            TokenKind::SchemeUnquoteSplicing => Self::SchemeUnquoteSplicing,
            TokenKind::SchemeBool => Self::SchemeBool,
            TokenKind::SchemeChar => Self::SchemeChar,
            TokenKind::SchemeString => Self::SchemeString,
            TokenKind::UnterminatedSchemeString => Self::UnterminatedSchemeString,
            TokenKind::SchemeAtom => Self::SchemeAtom,
            TokenKind::Error => Self::Error,
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn to_u16_matches_declaration_order() {
        for (index, kind) in ALL.iter().enumerate() {
            assert_eq!(
                kind.to_u16(),
                u16::try_from(index).expect("fewer than u16::MAX variants"),
                "{kind:?} at index {index} disagrees with its declared discriminant"
            );
        }
    }

    #[test]
    fn from_u16_round_trips_every_variant() {
        for &kind in ALL {
            assert_eq!(SyntaxKind::from_u16(kind.to_u16()), Some(kind));
        }
        assert_eq!(SyntaxKind::from_u16(u16::MAX), None);
    }

    #[test]
    fn every_token_kind_maps_to_a_distinct_syntax_kind() {
        use std::collections::HashSet;
        let all_token_kinds = [
            TokenKind::Whitespace,
            TokenKind::LineComment,
            TokenKind::BlockComment,
            TokenKind::UnterminatedBlockComment,
            TokenKind::SchemeLineComment,
            TokenKind::SchemeBlockComment,
            TokenKind::UnterminatedSchemeBlockComment,
            TokenKind::SchemeDatumComment,
            TokenKind::Bom,
            TokenKind::Word,
            TokenKind::CommandWord,
            TokenKind::Shorthand,
            TokenKind::Unsigned,
            TokenKind::String,
            TokenKind::UnterminatedString,
            TokenKind::LBrace,
            TokenKind::RBrace,
            TokenKind::LDoubleAngle,
            TokenKind::RDoubleAngle,
            TokenKind::DoubleHyphen,
            TokenKind::DoubleUnderscore,
            TokenKind::VoiceSeparator,
            TokenKind::Punct,
            TokenKind::SchemeOpenList,
            TokenKind::SchemeOpenAtom,
            TokenKind::SchemeSandwichOpen,
            TokenKind::SchemeSandwichClose,
            TokenKind::UnrecognizedSchemeExtendedSymbol,
            TokenKind::SchemeLParen,
            TokenKind::SchemeRParen,
            TokenKind::SchemeVectorOpen,
            TokenKind::SchemeQuote,
            TokenKind::SchemeQuasiquote,
            TokenKind::SchemeUnquote,
            TokenKind::SchemeUnquoteSplicing,
            TokenKind::SchemeBool,
            TokenKind::SchemeChar,
            TokenKind::SchemeString,
            TokenKind::UnterminatedSchemeString,
            TokenKind::SchemeAtom,
            TokenKind::Error,
        ];
        let mapped: HashSet<SyntaxKind> =
            all_token_kinds.into_iter().map(SyntaxKind::from).collect();
        assert_eq!(mapped.len(), all_token_kinds.len());
        // `SourceFile` is node-level and is never produced by the `TokenKind` mapping.
        assert!(!mapped.contains(&SyntaxKind::SourceFile));
    }
}
