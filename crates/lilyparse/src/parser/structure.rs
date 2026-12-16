// SPDX-License-Identifier: MIT OR Apache-2.0

//! Top-level and structural grammar productions: `\version`, `\include`, `\language`, identifier
//! assignment, `\score`/`\book`/`\bookpart`, `\header`/`\layout`/`\paper`/ `\midi`, `\context`
//! nested inside `\layout`/`\midi`, and `\with`.
//!
//! `docs/LILYPOND-GRAMMAR.md` does not specify a lexical restriction on which structural block may
//! nest inside which — §6's "structural blocks nest as documented" finding is explicit that the
//! restriction real LilyPond enforces (`\paper` cannot appear inside `\score`) is a *semantic*
//! diagnostic, not a syntax error. This module therefore accepts any structural block, any property
//! assignment, and any music item inside `\score`/`\book`/`\bookpart`'s body generically; the
//! semantic layer is the honest place to enforce the narrower real-world rule.

use crate::lexer::TokenKind;
use crate::syntax::kind::SyntaxKind;

use super::driver::Parser;

/// The command words `parse_property_body` accepts as a nested block inside `\layout`/`\midi`.
const CONTEXT_BLOCK_COMMAND: &str = "context";

/// The length units LilyPond defines, `\mm` and its siblings.
const UNITS: &[&str] = &["mm", "cm", "in", "pt", "bp"];

/// The context-definition modifiers of LilyPond's `context_def_mod` production, each taking one
/// argument inside a `\\with { … }` or `\\context { … }` body.
const CONTEXT_DEF_MODS: &[&str] = &[
    "consists",
    "remove",
    "accepts",
    "denies",
    "alias",
    "defaultchild",
    "type",
    "description",
    "name",
];

impl Parser<'_> {
    /// The whole file: zero or more top-level items. Each becomes exactly one direct child node —
    /// or, for stray recovered content, one or more leaf/`ErrorNode` children — of `SourceFile`;
    /// see [`super::driver::Parse`]'s documentation for why that alone is the top-level-construct
    /// index incremental reparsing uses, with no parallel bookkeeping needed.
    pub(super) fn parse_source_file(&mut self) {
        loop {
            self.skip_trivia();
            if self.at_eof() {
                break;
            }
            let before = self.byte_pos();
            self.parse_top_level_item();
            if self.byte_pos() == before && !self.at_eof() {
                self.error_wrap_one("unexpected token", vec![]);
            }
        }
    }

    /// `pub(super)` (not merely private to this module) because `crate::parser::reentry` — the
    /// incremental-reparse bridge — reenters exactly here for a top-level construct, reusing this
    /// dispatch rather than duplicating it.
    pub(super) fn parse_top_level_item(&mut self) {
        if self.at_command("version") {
            self.parse_simple_command_string(SyntaxKind::Version);
        } else if self.at_command("include") {
            self.parse_simple_command_string(SyntaxKind::IncludeStmt);
        } else if self.at_command("language") {
            self.parse_simple_command_string(SyntaxKind::LanguageStmt);
        } else if self.at_command("score") {
            self.parse_structural_block(SyntaxKind::ScoreBlock);
        } else if self.at_command("book") {
            self.parse_structural_block(SyntaxKind::BookBlock);
        } else if self.at_command("bookpart") {
            self.parse_structural_block(SyntaxKind::BookPartBlock);
        } else if self.at_command("header") {
            self.parse_property_block(SyntaxKind::HeaderBlock, false);
        } else if self.at_command("layout") {
            self.parse_property_block(SyntaxKind::LayoutBlock, true);
        } else if self.at_command("paper") {
            self.parse_property_block(SyntaxKind::PaperBlock, true);
        } else if self.at_command("midi") {
            self.parse_property_block(SyntaxKind::MidiBlock, true);
        } else if self.current() == Some(TokenKind::Word) && self.looks_like_assignment() {
            self.parse_assignment();
        } else {
            // A bare top-level music expression (real LilyPond permits exactly one; this crate
            // does not enforce that count, per this module's own documentation), or — via the
            // music grammar's own fallback — an `ErrorNode`-wrapped stray token.
            self.parse_music_item();
        }
    }

    /// Whether the current word starts `name = value` or a dotted `name.path = value`, such as
    /// `fonts.roman = "…"` or `top-system-spacing.basic-distance = #10`.
    pub(super) fn looks_like_assignment(&mut self) -> bool {
        let mut next = 1;
        while self.nth(next) == Some(TokenKind::Punct)
            && self.nth_text(next) == "."
            && self.nth(next + 1) == Some(TokenKind::Word)
        {
            next += 2;
        }
        self.nth(next) == Some(TokenKind::Punct) && self.nth_text(next) == "="
    }

    /// `\version "…"`, `\include "…"`, `\language "…"` — identical shape, three different
    /// [`SyntaxKind`]s.
    fn parse_simple_command_string(&mut self, kind: SyntaxKind) {
        self.start_node(kind);
        self.bump(); // the command word
        self.skip_trivia();
        if self.current() == Some(TokenKind::String) {
            self.bump();
        } else {
            self.error_wrap_one("expected a string", vec![TokenKind::String]);
        }
        self.finish_node();
    }

    /// `identifier = value`, at any scope reachable from [`Parser::parse_value`]'s callers (top
    /// level, inside a property block, inside a music sequence).
    pub(super) fn parse_assignment(&mut self) {
        self.start_node(SyntaxKind::Assignment);
        self.bump(); // the identifier
        while self.at_punct('.') {
            self.bump();
            self.bump(); // the next segment of the path
        }
        self.bump(); // '='
        self.skip_trivia();
        let tweaked = self.at_command("tweak");
        self.parse_value();
        // `name = \tweak … \>`: the tweaked event is part of the value.
        if tweaked
            && matches!(
                self.current(),
                Some(TokenKind::CommandWord | TokenKind::Shorthand)
            )
            && !self.at_top_level_sync()
        {
            self.bump();
        }
        self.finish_node();
    }

    fn parse_structural_block(&mut self, kind: SyntaxKind) {
        self.start_node(kind);
        self.bump();
        self.parse_braced_structural_body(kind);
        self.finish_node();
    }

    /// The `{ … }` body of `\score`/`\book`/`\bookpart`.
    ///
    /// # Why `\score` cannot nest inside `\score`
    ///
    /// `docs/LILYPOND-GRAMMAR.md` §6's "structural blocks nest as documented" finding covers
    /// `\paper`-versus-`\layout`, a *semantic* restriction this crate deliberately does not
    /// enforce. Real LilyPond's restriction on `\score`/`\book`/`\bookpart` nesting inside `\score`
    /// is different in kind: it is exactly the cascading-recovery scenario
    /// (`fixtures/errors/unbalanced-brace-toplevel-cascade.ly`) — an unclosed `\score` body
    /// immediately followed by a second, sibling `\score`. Treating a bare `\score`/`\book`/
    /// `\bookpart` reached inside a `ScoreBlock` body as a synchronisation signal, exactly like
    /// [`Parser::at_top_level_sync`] does for plain music, is what turns that into the intended
    /// single, accurate diagnostic instead of silently nesting the second score inside the first's
    /// unclosed body. `\book`/`\bookpart` bodies keep accepting nested `\score`/
    /// `\book`/`\bookpart` freely, since that nesting is genuinely legal.
    pub(super) fn parse_braced_structural_body(&mut self, enclosing: SyntaxKind) {
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        let reject_nested_score_book = enclosing == SyntaxKind::ScoreBlock;
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            let starts_score_book_or_bookpart =
                self.at_command("score") || self.at_command("book") || self.at_command("bookpart");
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || (reject_nested_score_book && starts_score_book_or_bookpart) {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if self.at_command("header") {
                self.parse_property_block(SyntaxKind::HeaderBlock, false);
            } else if self.at_command("layout") {
                self.parse_property_block(SyntaxKind::LayoutBlock, true);
            } else if self.at_command("paper") {
                self.parse_property_block(SyntaxKind::PaperBlock, true);
            } else if self.at_command("midi") {
                self.parse_property_block(SyntaxKind::MidiBlock, true);
            } else if self.at_command("score") {
                self.parse_structural_block(SyntaxKind::ScoreBlock);
            } else if self.at_command("book") {
                self.parse_structural_block(SyntaxKind::BookBlock);
            } else if self.at_command("bookpart") {
                self.parse_structural_block(SyntaxKind::BookPartBlock);
            } else if self.current() == Some(TokenKind::Word) && self.looks_like_assignment() {
                self.parse_assignment();
            } else {
                self.parse_music_item();
            }
        }
        self.exit();
    }

    /// `\header { name = value … }`, `\layout { … }`, `\paper { … }`, `\midi { … }`: a sequence of
    /// `identifier = value` fields, generic (not a fixed enumeration of known property names — that
    /// belongs to the builtin database), plus, for the output definitions
    /// (`allow_context_blocks`: every one but `\header`), nested `\context { … }` blocks and the
    /// name of an earlier definition to start from — first in the body, the only place LilyPond
    /// takes one.
    ///
    /// Each body also takes embedded Scheme evaluated for its effect — `\paper {
    /// #(set-paper-size "a4landscape") }` is the Notation Reference's own way to set a paper size,
    /// and `paper-size = "a3landscape"` is silently ignored by 2.24.4. LilyPond 2.24.4 and 2.26.0
    /// both compile `#(…)` in all four blocks, top-level and inside `\score`, with no warning, and
    /// the paper size is applied (observed while generating projects).
    fn parse_property_block(&mut self, kind: SyntaxKind, allow_context_blocks: bool) {
        self.start_node(kind);
        self.bump();
        self.parse_property_body(allow_context_blocks);
        self.finish_node();
    }

    fn parse_property_body(&mut self, allow_context_blocks: bool) {
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        self.enter();
        self.bump();
        // Only the first item of a body can name the definition the block starts from.
        let mut opening = true;
        loop {
            self.skip_trivia();
            let is_opening = std::mem::replace(&mut opening, false);
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if allow_context_blocks && self.at_command(CONTEXT_BLOCK_COMMAND) {
                self.parse_context_def_block();
            } else if self.current() == Some(TokenKind::Word) && self.looks_like_assignment() {
                self.parse_assignment();
            } else if matches!(
                self.current(),
                Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom)
            ) {
                self.parse_scheme_datum();
            } else if self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if let Some(arity) = self
                .output_function_arity()
                .filter(|_| allow_context_blocks)
            {
                self.parse_output_function_call(arity);
            } else if allow_context_blocks
                && is_opening
                && self.current() == Some(TokenKind::CommandWord)
            {
                // `\layout { \name … }`: an earlier output definition, by name, that this block
                // starts from. Shaped as the zero-argument call any `\name` is.
                self.start_node(SyntaxKind::MusicFunctionCall);
                self.bump();
                self.finish_node();
            } else {
                self.error_wrap_one("expected a property assignment", vec![]);
            }
        }
        self.exit();
    }

    /// How many arguments the current command takes, if it is one LilyPond itself defines that
    /// takes no music: the kind an output definition calls for its effect, `\enablePerStaffTiming`
    /// or `\inherit-acceptability "A" "B"`. `None` for anything else, and for every command when
    /// the parse has no database.
    fn output_function_arity(&mut self) -> Option<usize> {
        if self.current() != Some(TokenKind::CommandWord) {
            return None;
        }
        let name = self.current_text_owned();
        let function = self
            .builtins()?
            .music_function(name.trim_start_matches('\\'))?;
        let takes_music = function
            .argument_predicates
            .iter()
            .any(|predicate| predicate.contains("music"));
        (!takes_music).then_some(function.arity)
    }

    fn parse_output_function_call(&mut self, arity: usize) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        for _ in 0..arity {
            match self.current() {
                Some(TokenKind::Word) if self.looks_like_assignment() => break,
                Some(TokenKind::String | TokenKind::Word | TokenKind::Unsigned) => self.bump(),
                Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                    self.skip_trivia();
                    self.parse_scheme_datum();
                }
                _ => break,
            }
        }
        self.finish_node();
    }

    /// `\context { \Voice … }`, nested inside `\layout`/`\midi`: the context-type command word,
    /// then the same `{ … }` body [`Parser::parse_with_block`] uses.
    fn parse_context_def_block(&mut self) {
        self.start_node(SyntaxKind::ContextDefBlock);
        self.bump(); // '\context'
        self.parse_context_or_with_body();
        self.finish_node();
    }

    /// `\with { … }`, modifying a `\new`-created context.
    pub(super) fn parse_with_block(&mut self) {
        self.start_node(SyntaxKind::WithBlock);
        self.bump(); // '\with'
        self.parse_context_or_with_body();
        self.finish_node();
    }

    /// The `{ … }` body shared by `\with` and a `\layout`/`\midi`-nested `\context`: a sequence of
    /// property assignments and `\override`/`\set`-shaped statements
    /// (`fixtures/overrides/context-scopes.ly`'s `\with { \override StaffSymbol.line-count = #3 }`
    /// is exactly this — plain `identifier = value` is not the only shape these blocks take) —
    /// reusing the music grammar's own statement productions via [`Parser::parse_music_item`]
    /// rather than inventing a parallel one.
    fn parse_context_or_with_body(&mut self) {
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.unclosed("'{'", vec![TokenKind::LBrace]);
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else if self.current() == Some(TokenKind::Word) && self.looks_like_assignment() {
                // Checked before `at_top_level_sync`, deliberately: an assignment is ordinary,
                // expected content in this body (`\with { instrumentName = "Violin" }`), not
                // evidence of an unclosed construct the way it would be inside plain music.
                self.parse_assignment();
            } else if CONTEXT_DEF_MODS.iter().any(|name| self.at_command(name)) {
                self.parse_context_def_mod();
            } else if self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            } else {
                self.parse_music_item();
            }
        }
        self.exit();
    }

    /// `\consists Engraver`, `\remove "Performer"`, `\accepts Voice`, …: LilyPond's
    /// `context_def_mod` followed by its one argument — a string, a symbol or embedded Scheme.
    /// Parsed as one [`SyntaxKind::MusicFunctionCall`], the shape `\clef treble` already takes, so
    /// the formatter keeps the statement on one line instead of treating its argument as a second
    /// item (found while generating `\remove Staff_performer` for tablature).
    fn parse_context_def_mod(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        match self.current() {
            Some(TokenKind::Word | TokenKind::String) => self.bump(),
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.parse_scheme_datum();
            }
            _ => {}
        }
        self.finish_node();
    }

    /// A value: an assignment's, an `\override`'s, or a property field's right-hand side. One of
    /// a string, a number (optionally followed immediately by a unit command word, `10\mm`), a
    /// markup expression, a Scheme datum, music (sequential/simultaneous — a bare assignment's
    /// RHS takes this shape), or a bare word/command word (a reference, or a colour-constant-
    /// shaped name such as `\red`). Anything else is the honest, single-token recovery fallback.
    /// Whether the current command word begins a music expression with its own production —
    /// `mel = \relative c' { … }`, the most common assignment LilyPond source contains. Any other
    /// command word in value position (a variable reference, `\default`) stays a bare token:
    /// this crate cannot know the arity of a function it has no production for, and parsing its
    /// arguments as siblings would be the flat fallback's guess made in a new place.
    pub(super) fn at_music_valued_command(&mut self) -> bool {
        const MUSIC_VALUED: &[&str] = &[
            "relative",
            "absolute",
            "fixed",
            "transpose",
            "tag",
            "keepWithTag",
            "removeWithTag",
            "repeat",
            "tuplet",
            "times",
            "new",
            "context",
            "grace",
            "acciaccatura",
            "appoggiatura",
            "afterGrace",
            "lyricmode",
            "addlyrics",
            "lyricsto",
            "chordmode",
            "chords",
            "drummode",
            "figuremode",
            "figures",
        ];
        MUSIC_VALUED.iter().any(|name| self.at_command(name))
    }

    /// Whether the value is a block, `layoutName = \layout { … }`.
    fn at_block_value(&mut self) -> bool {
        const BLOCK_VALUED: &[&str] = &[
            "score", "book", "bookpart", "header", "layout", "paper", "midi", "with",
        ];
        self.nth(1) == Some(TokenKind::LBrace)
            && BLOCK_VALUED.iter().any(|name| self.at_command(name))
    }

    /// A number from its first digit: an optional decimal part and an optional unit, `3.5\cm`.
    fn parse_number(&mut self) {
        self.bump();
        if self.immediately_adjacent()
            && self.at_punct('.')
            && self.nth(1) == Some(TokenKind::Unsigned)
        {
            self.bump();
            self.bump();
        }
        // A command written against the number is its unit; set apart, only a unit's own name is,
        // so that the command after `\override Stem.length = 7` stays its own item.
        if self.current() == Some(TokenKind::CommandWord)
            && (self.immediately_adjacent() || UNITS.iter().any(|unit| self.at_command(unit)))
        {
            self.bump();
        }
    }

    pub(super) fn parse_value(&mut self) {
        self.skip_trivia();
        match self.current() {
            Some(TokenKind::Unsigned) => self.parse_number(),
            Some(TokenKind::Punct)
                if (self.at_punct('-') || self.at_punct('+'))
                    && self.nth(1) == Some(TokenKind::Unsigned) =>
            {
                self.bump(); // the sign
                self.parse_number();
            }
            Some(TokenKind::CommandWord) if self.at_command("tweak") => self.parse_tweak_stmt(),
            Some(TokenKind::CommandWord) if self.at_block_value() => {
                self.skip_trivia();
                if self.at_command("with") {
                    self.parse_with_block();
                } else {
                    self.parse_top_level_item();
                }
            }
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.parse_scheme_datum();
            }
            Some(TokenKind::LBrace) => self.parse_sequential_music(),
            Some(TokenKind::LDoubleAngle) => self.parse_simultaneous_music(),
            Some(TokenKind::CommandWord)
                if self.at_command("markup") || self.at_command("markuplist") =>
            {
                self.parse_markup_expr();
            }
            Some(TokenKind::CommandWord) if self.at_music_valued_command() => {
                self.parse_music_item();
            }
            Some(
                TokenKind::String | TokenKind::CommandWord | TokenKind::Word | TokenKind::Shorthand,
            ) => self.bump(),
            _ => self.error_wrap_one("expected a value", vec![]),
        }
    }
}
