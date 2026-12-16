// SPDX-License-Identifier: MIT OR Apache-2.0

//! Mode grammars: `\lyricmode`/`\addlyrics`/`\lyricsto`, `\chordmode`/`\chords`,
//! `\figuremode`/`\figures`, `\drummode` — and embedded Scheme, which is not a "mode grammar" in
//! the same sense but is parsed here because it shares this module's central idea: **consume
//! without decomposing**, letting the lexer's own mode-stack bookkeeping (already correct, per
//! `docs/LILYPOND-GRAMMAR.md` §1–3) tell this crate where a region ends.
//!
//! # Embedded Scheme is opaque by depth, not by parens
//!
//! [`Parser::parse_scheme_datum`] does not count parentheses itself — that is exactly the
//! `docs/LILYPOND-GRAMMAR.md` finding 4 mistake (`#\)` is one token whose payload looks like a
//! delimiter; a naive counter desynchronises on it). Instead it watches
//! [`Parser::current_depth`], the lexer's own mode-stack depth recorded per token
//! (`super::driver::Parser`'s field documentation): a Scheme datum — including a `#{ … #}`
//! sandwich nested inside it, including further Scheme frames nested inside *that* — is exactly
//! the run of tokens during which the stack depth stays above what it was before the opening
//! delimiter. This reuses the lexer's already-correct Scheme-reader-aware bookkeeping instead of
//! re-deriving it, and is `O(1)` additional parser stack depth regardless of how deeply the datum
//! itself nests, for the same reason `crate::lexer::scheme`'s own datum-skipper is iterative.

use crate::lexer::TokenKind;
use crate::syntax::kind::SyntaxKind;

use super::driver::Parser;

impl Parser<'_> {
    // ---- embedded Scheme ----

    /// One embedded Scheme region: `#( … )`, `$( … )`, a bare `#`/`$`-prefixed atom, or (when
    /// reached from inside one of those) a `#{ … #}` sandwich. Wrapped in a single opaque
    /// [`SyntaxKind::SchemeExpr`] — this crate parses only far enough to find the end (ADR-0002),
    /// never Scheme's own grammar.
    pub(super) fn parse_scheme_datum(&mut self) {
        self.start_node(SyntaxKind::SchemeExpr);
        let depth_before = self.current_depth();
        self.bump(); // '#(' / '$(' / a bare '#'/'$' atom-prefix
        while !self.at_eof() && self.current_depth() > depth_before {
            self.bump();
        }
        if self.current_depth() > depth_before {
            self.unclosed("the end of this embedded Scheme region", vec![]);
        }
        self.finish_node();
    }

    // ---- \lyricmode / \addlyrics / \lyricsto ----

    pub(super) fn parse_lyric_music(&mut self) {
        self.start_node(SyntaxKind::LyricMusic);
        // `\lyricsto "voice" \words` and `\addlyrics \words` take a lyrics identifier as well as a
        // `{ … }` body; `\lyricmode \words` does not. LilyPond 2.24.4 and 2.26.0 both compile the
        // first two and refuse the third with `unexpected MUSIC_IDENTIFIER` (the authoring tools,
        // observed while generating SATB projects, whose `\new Lyrics \lyricsto "soprano"
        // \sopranoLyrics` is the Notation Reference's own choir template).
        let takes_identifier = self.at_command("lyricsto") || self.at_command("addlyrics");
        self.bump(); // \lyricmode / \addlyrics / \lyricsto
        self.skip_trivia();
        if self.current() == Some(TokenKind::String) {
            self.bump(); // \lyricsto's context-name argument
        }
        self.skip_trivia();
        if takes_identifier && self.current() == Some(TokenKind::CommandWord) {
            self.bump(); // the lyrics, by name
            self.finish_node();
            return;
        }
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            self.finish_node();
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            self.finish_node();
            return;
        }
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            }
            self.parse_lyric_item();
        }
        self.exit();
        self.finish_node();
    }

    /// One lyric-mode item: a bare quoted syllable or a lone number are the two shapes
    /// [`Parser::parse_music_item`] does not already cover; a syllable, a hyphen (`--`), an
    /// extender (`__`), a nested `\set`/`\markup`, and anything else fall through to it directly —
    /// see the module documentation for why that reuse is sound rather than a shortcut.
    fn parse_lyric_item(&mut self) {
        self.skip_trivia();
        match self.current() {
            Some(
                TokenKind::String
                | TokenKind::Unsigned
                | TokenKind::DoubleHyphen
                | TokenKind::DoubleUnderscore,
            ) => {
                self.bump();
            }
            _ => self.parse_music_item(),
        }
    }

    // ---- \chordmode / \chords ----

    pub(super) fn parse_chordmode_music(&mut self) {
        self.start_node(SyntaxKind::ChordModeMusic);
        self.bump(); // \chordmode / \chords
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            self.finish_node();
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            self.finish_node();
            return;
        }
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if self.current() == Some(TokenKind::Word) {
                self.parse_chordmode_note();
            } else {
                self.parse_music_item();
            }
        }
        self.exit();
        self.finish_node();
    }

    /// One chord: root, octave marks, a duration (attaching to the whole chord, exactly like
    /// [`SyntaxKind::ChordEvent`]), an optional `:`-introduced, dot-separated modifier chain, and
    /// an optional `/bass`.
    ///
    /// # Why the modifier chain is whitespace-sensitive
    ///
    /// `c:m7.9 d:7` must not read `d` as one more modifier of the first chord — real LilyPond's
    /// own chord-mode lexer is sensitive to this the same way; this crate's generic lexer is not
    /// mode-aware in that sense (`docs/LILYPOND-GRAMMAR.md` §6), so the parser recovers the
    /// distinction the only way it can: a modifier continues only while
    /// [`Parser::immediately_adjacent`] holds, which is true exactly when the source wrote no
    /// whitespace between the two tokens.
    fn parse_chordmode_note(&mut self) {
        self.start_node(SyntaxKind::ChordModeNote);
        self.bump(); // root
        while self.immediately_adjacent() && (self.at_punct('\'') || self.at_punct(',')) {
            self.bump();
        }
        if self.immediately_adjacent() {
            self.try_parse_duration();
        }
        if self.immediately_adjacent() && self.at_punct(':') {
            self.bump();
            while self.immediately_adjacent()
                && (matches!(self.current(), Some(TokenKind::Word | TokenKind::Unsigned))
                    || self.at_punct('.'))
            {
                self.bump();
            }
        }
        if self.immediately_adjacent() && self.at_punct('/') {
            self.bump();
            if self.immediately_adjacent() && self.current() == Some(TokenKind::Word) {
                self.bump(); // bass note
            }
        }
        self.finish_node();
    }

    // ---- \figuremode / \figures ----

    pub(super) fn parse_figuremode_music(&mut self) {
        self.start_node(SyntaxKind::FigureModeMusic);
        self.bump(); // \figuremode / \figures
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            self.finish_node();
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            self.finish_node();
            return;
        }
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if self.at_punct('<') {
                self.parse_figure_group();
            } else {
                self.parse_music_item();
            }
        }
        self.exit();
        self.finish_node();
    }

    /// One `< … >` figured-bass group: numbers, accidental markers, an augmented/diminished `/`
    /// or a bare `_` (silence/continuation) — `docs/LILYPOND-GRAMMAR.md` §6's
    /// `fixtures/syntax/figuremode.ly` shapes — plus an optional duration attaching to the group
    /// as a whole.
    fn parse_figure_group(&mut self) {
        self.start_node(SyntaxKind::FigureGroup);
        self.bump(); // '<'
        loop {
            self.skip_trivia();
            if self.at_punct('>') {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'>'", vec![]);
                break;
            } else if self.current() == Some(TokenKind::Unsigned)
                || matches!(self.current_punct_char(), Some('_' | '+' | '-' | '!' | '/'))
            {
                self.bump();
            } else {
                self.error_wrap_one("unexpected token in figure group", vec![]);
            }
        }
        if self.immediately_adjacent() {
            self.try_parse_duration();
        }
        self.finish_node();
    }

    // ---- \drummode ----

    pub(super) fn parse_drummode_music(&mut self) {
        self.start_node(SyntaxKind::DrumModeMusic);
        self.bump(); // \drummode
        self.parse_generic_braced_body();
        self.finish_node();
    }
}
