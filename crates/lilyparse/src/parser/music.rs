// SPDX-License-Identifier: MIT OR Apache-2.0

//! Musical-expression grammar: sequential/simultaneous music, notes, chords, durations, postfix
//! events, spanners, `\repeat`/`\alternative`, `\tuplet`/`\times`, `\relative`/`\absolute`/ grace
//! notes, `\new`/`\context`, and `\override`/`\set`/`\unset`/`\revert`/`\tweak`/`\once`.
//!
//! # One dispatcher, flat siblings
//!
//! [`Parser::parse_music_item`] is the single entry point every music-bearing context calls once
//! per item — a sequential body, a simultaneous body, a bare top-level expression, a `\repeat`
//! alternative, a grace-note argument. Postfix events, spanner tokens (`(` `)` `\( \)` `[` `]` `~`
//! `|`) and script events are **not** nested inside the note/chord they logically decorate; per
//! `docs/LILYPOND-GRAMMAR.md`, they are parsed as separate, later calls to
//! [`Parser::parse_music_item`] within the same enclosing sequence, which is what makes them
//! *siblings* in the tree without this module doing anything special to arrange it — the flat
//! dispatch loop already produces that shape for free.
//!
//! # Known commands vs. the honest fallback
//!
//! Every backslash command with a genuinely fixed, LilyPond-own grammar shape — `\repeat`,
//! `\tuplet`/`\times`, `\new`/`\context`, `\relative`/`\absolute`, the grace-note family,
//! `\clef`/`\key`/`\time`/`\tempo`, `\override`/`\set`/`\unset`/`\revert`/`\tweak`/`\once` — gets
//! its own production. Everything else, including every dynamic and articulation command name
//! this crate has no built-in table for (`\p`, `\f`, `\arpeggio`, `\fermata`, …), is
//! lexically indistinguishable from a user-defined music function this crate cannot know the
//! arity of, and is parsed identically to one: a bare [`SyntaxKind::MusicFunctionCall`] with zero
//! arguments, per `docs/LILYPOND-GRAMMAR.md` §7's honest fallback. This is not a gap to fill in
//! later — it is the documented, deliberate boundary ADR-0002 draws.

use crate::lexer::TokenKind;
use crate::syntax::kind::SyntaxKind;

use super::driver::Parser;

/// Single ASCII characters this grammar recognises as ordinary music-sequence punctuation
/// (spanners, the bar check, chord/octave/duration punctuation already handled by their own
/// productions before falling through here). Anything else lexed as [`TokenKind::Punct`] is
/// genuinely unrecognised — the `{ c4 d4 @@@ e4 f4 }` case — and is wrapped in one
/// [`SyntaxKind::ErrorNode`] instead.
const RECOGNISED_MUSIC_PUNCT: &[char] = &[
    '(', ')', '~', '|', '.', '*', '/', '\'', ',', '!', '?', ':', '=', '[', ']', '>',
];

/// Commands whose argument is a symbol list written bare, `\omit Staff.BarNumber`, and whether
/// that list starts with a context or grob name. Those two also take music, which a capital letter
/// tells apart from a note.
const SYMBOL_LIST_COMMANDS: &[(&str, bool)] = &[
    ("hide", true),
    ("omit", true),
    ("accidentalStyle", false),
    ("offset", false),
    ("overrideProperty", false),
];

impl Parser<'_> {
    /// One music item: a note/rest/skip, a chord, nested compound music, a spanner or postfix
    /// token, a known or unknown backslash command, an embedded Scheme datum, or — as the total
    /// fallback — one [`SyntaxKind::ErrorNode`]-wrapped token. Always consumes at least one
    /// token when one is available.
    pub(super) fn parse_music_item(&mut self) {
        self.skip_trivia();
        match self.current() {
            Some(TokenKind::LBrace) => self.parse_sequential_music(),
            Some(TokenKind::LDoubleAngle) => self.parse_simultaneous_music(),
            Some(TokenKind::Word) => self.parse_note_event(),
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.parse_scheme_datum();
            }
            Some(TokenKind::CommandWord) => self.parse_command_music_item(),
            Some(TokenKind::Punct) => self.parse_punct_music_item(),
            // Outside lyric mode `--` and `__` are a direction and an articulation shorthand:
            // `c--` is a tenuto, `c__` a portato below. Lyric mode handles them before reaching
            // this dispatcher (`modes.rs`), where they are a hyphen and an extender.
            Some(TokenKind::DoubleHyphen | TokenKind::DoubleUnderscore) => {
                self.start_node(SyntaxKind::ScriptEvent);
                self.bump();
                self.finish_node();
            }
            Some(
                TokenKind::Shorthand
                | TokenKind::VoiceSeparator
                // A string or number in music position is the argument of a command whose arity
                // this crate does not know — `\bar "|."`, `\partial 8`, `\ottava 1` — kept as a
                // token of the sequence it appears in, the same honest fallback that command
                // itself gets, rather than reported as a syntax error in valid source.
                | TokenKind::String
                | TokenKind::Unsigned,
            ) => self.bump(),
            Some(_) => self.error_wrap_one("unexpected token", vec![]),
            None => {}
        }
    }

    fn parse_punct_music_item(&mut self) {
        match self.current_punct_char() {
            Some('<') => self.parse_chord_event(),
            Some('-' | '^' | '_') => self.parse_script_event(),
            Some(c) if RECOGNISED_MUSIC_PUNCT.contains(&c) => self.bump(),
            _ => self.error_wrap_one("unexpected character", vec![]),
        }
    }

    fn parse_command_music_item(&mut self) {
        if self.at_command("repeat") {
            self.parse_repeat_expr();
        } else if self.at_command("alternative") {
            self.parse_alternative_expr();
        } else if self.at_command("tuplet") || self.at_command("times") {
            self.parse_tuplet_expr();
        } else if self.at_command("new") || self.at_command("context") {
            self.parse_new_context_expr();
        } else if self.at_command("override") {
            self.parse_override_stmt();
        } else if self.at_command("set") {
            self.parse_set_stmt();
        } else if self.at_command("unset") {
            self.parse_unset_stmt();
        } else if self.at_command("revert") {
            self.parse_revert_stmt();
        } else if self.at_command("tweak") {
            self.parse_tweak_stmt();
        } else if self.at_command("once") {
            self.parse_once_modifier();
        } else if self.at_command("markup") || self.at_command("markuplist") {
            self.parse_markup_expr();
        } else if self.at_command("relative") || self.at_command("absolute") {
            self.parse_relative_or_absolute();
        } else if self.at_command("fixed") {
            self.parse_fixed_expr();
        } else if self.at_command("transpose") {
            self.parse_transpose_expr();
        } else if self.at_command("tag")
            || self.at_command("keepWithTag")
            || self.at_command("removeWithTag")
        {
            self.parse_tag_expr();
        } else if self.at_command("grace")
            || self.at_command("acciaccatura")
            || self.at_command("appoggiatura")
        {
            self.parse_grace_expr();
        } else if self.at_command("afterGrace") {
            self.parse_after_grace_expr();
        } else if self.at_command("clef") {
            self.parse_clef_stmt();
        } else if self.at_command("key") {
            self.parse_key_stmt();
        } else if self.at_command("transposition") {
            self.parse_transposition_stmt();
        } else if self.at_command("time") {
            self.parse_time_stmt();
        } else if self.at_command("tempo") {
            self.parse_tempo_stmt();
        } else if self.at_command("lyricmode")
            || self.at_command("addlyrics")
            || self.at_command("lyricsto")
        {
            self.parse_lyric_music();
        } else if self.at_command("chordmode") || self.at_command("chords") {
            self.parse_chordmode_music();
        } else if self.at_command("drummode") {
            self.parse_drummode_music();
        } else if self.at_command("figuremode") || self.at_command("figures") {
            self.parse_figuremode_music();
        } else if self.at_command("change") {
            self.parse_change_stmt();
        } else if let Some(&(_, capitalised)) = SYMBOL_LIST_COMMANDS
            .iter()
            .find(|(name, _)| self.at_command(name))
        {
            self.parse_symbol_list_command(capitalised);
        } else {
            self.parse_unknown_command_fallback();
        }
    }

    /// `\change Staff = "lower"`. The `=` belongs to the command: left to the sequence, `Staff =`
    /// would read as the assignment that marks an unclosed construct.
    fn parse_change_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \change
        if self.current() == Some(TokenKind::Word) {
            self.bump(); // context type
        }
        if self.at_punct('=') {
            self.bump();
            self.parse_context_id();
        }
        self.finish_node();
    }

    /// A context's name: a string, a bare symbol or embedded Scheme.
    fn parse_context_id(&mut self) {
        match self.current() {
            Some(TokenKind::String | TokenKind::Word) => self.bump(),
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.skip_trivia();
                self.parse_scheme_datum();
            }
            _ => {}
        }
    }

    /// One of [`SYMBOL_LIST_COMMANDS`], with its list when it is written bare. A list written in
    /// Scheme, or a music argument, is left to the enclosing sequence.
    fn parse_symbol_list_command(&mut self, capitalised: bool) {
        // `\offset property value Grob` names the grob after the value.
        let names_grob_last = self.at_command("offset");
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        let listed =
            self.current() == Some(TokenKind::Word) && (!capitalised || self.at_capitalised_word());
        if listed {
            self.parse_symbol_list();
            if names_grob_last
                && matches!(
                    self.current(),
                    Some(
                        TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom | TokenKind::Unsigned
                    )
                )
            {
                self.parse_value();
                if self.at_capitalised_word() {
                    self.parse_symbol_list();
                }
            }
        }
        self.finish_node();
    }

    fn at_capitalised_word(&mut self) -> bool {
        self.current() == Some(TokenKind::Word)
            && self.current_text().starts_with(char::is_uppercase)
    }

    /// `Grob` or `Context.Grob`, from its first word. Unlike [`Parser::parse_property_path`], it
    /// ends at its last word, since nothing has to follow it.
    fn parse_symbol_list(&mut self) {
        self.skip_trivia();
        self.start_node(SyntaxKind::PropertyPath);
        self.bump();
        while self.at_punct('.') && self.nth(1) == Some(TokenKind::Word) {
            self.bump();
            self.bump();
        }
        self.finish_node();
    }

    /// The honest fallback (`docs/LILYPOND-GRAMMAR.md` §7): the command word alone, zero
    /// arguments. Covers every command this crate has no fixed grammar shape or arity table for —
    /// truly unknown user commands *and* every dynamic/articulation command name alike, since the
    /// two are lexically indistinguishable without a table this crate deliberately does not carry.
    fn parse_unknown_command_fallback(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.finish_node();
    }

    // ---- sequential / simultaneous music ----

    pub(super) fn parse_sequential_music(&mut self) {
        self.skip_trivia();
        if self.current() != Some(TokenKind::LBrace) {
            self.error_wrap_one("expected '{'", vec![TokenKind::LBrace]);
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        self.start_node(SyntaxKind::SequentialMusic);
        self.enter();
        self.bump();
        self.parse_items_until_rbrace();
        self.exit();
        self.finish_node();
    }

    pub(super) fn parse_simultaneous_music(&mut self) {
        self.skip_trivia();
        if self.current() != Some(TokenKind::LDoubleAngle) {
            self.error_wrap_one("expected '<<'", vec![TokenKind::LDoubleAngle]);
            return;
        }
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        self.start_node(SyntaxKind::SimultaneousMusic);
        self.enter();
        self.bump();
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RDoubleAngle) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'>>'", vec![TokenKind::RDoubleAngle]);
                break;
            }
            self.parse_music_item();
        }
        self.exit();
        self.finish_node();
    }

    /// A `{ … }` body whose items are parsed generically via [`Parser::parse_music_item`], with
    /// no other structure of its own — `\drummode`'s body, whose words are lexically
    /// note-shaped and need no dedicated item grammar (`docs/LILYPOND-GRAMMAR.md` §6).
    pub(super) fn parse_generic_braced_body(&mut self) {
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
        self.parse_items_until_rbrace();
        self.exit();
    }

    /// Items up to and including a matching `}`, or resynchronisation at end of input / a
    /// top-level-sync token — exactly **one** `unclosed` diagnostic either way. Assumes the opening
    /// `{` has already been consumed by the caller.
    fn parse_items_until_rbrace(&mut self) {
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            }
            self.parse_music_item();
        }
    }

    /// A single compound-music argument: `{ … }`, `<< … >>`, or — since several music functions
    /// (`\grace c8`, `\repeat unfold 2 c4`) take an unbraced single event — one ordinary music
    /// item as the total fallback.
    pub(super) fn parse_compound_music(&mut self) {
        self.skip_trivia();
        if self.at_eof() {
            self.unclosed("music", vec![]);
            return;
        }
        match self.current() {
            Some(TokenKind::LBrace) => self.parse_sequential_music(),
            Some(TokenKind::LDoubleAngle) => self.parse_simultaneous_music(),
            _ => self.parse_music_item(),
        }
    }

    // ---- notes, chords, durations ----

    fn parse_note_event(&mut self) {
        self.start_node(SyntaxKind::NoteEvent);
        self.bump(); // the note-mode word — opaque, per finding 5
        while self.immediately_adjacent() && self.at_octave_mark() {
            self.bump();
        }
        if self.immediately_adjacent() {
            self.try_parse_duration();
        }
        self.finish_node();
    }

    fn at_octave_mark(&mut self) -> bool {
        self.at_punct('\'') || self.at_punct(',')
    }

    /// A pitch with no duration: a `\relative`/`\key` starting-pitch argument.
    fn parse_bare_pitch(&mut self) {
        self.start_node(SyntaxKind::NoteEvent);
        self.bump();
        while self.immediately_adjacent() && self.at_octave_mark() {
            self.bump();
        }
        self.finish_node();
    }

    fn parse_chord_event(&mut self) {
        self.start_node(SyntaxKind::ChordEvent);
        self.bump(); // '<'
        loop {
            self.skip_trivia();
            if self.at_punct('>') {
                self.bump();
                break;
            } else if self.at_eof() || self.at_top_level_sync() {
                self.unclosed("'>'", vec![]);
                break;
            }
            self.parse_chord_item();
        }
        if self.immediately_adjacent() {
            self.try_parse_duration();
        }
        self.finish_node();
    }

    /// One item between `<` and `>`: a pitch, or something attached to one pitch or preparing the
    /// next — an articulation, a fingering or string number, a tie, a slur, a `\tweak`, a command
    /// such as `\parenthesize`. Postfix events are siblings of their pitch, as in a sequence.
    fn parse_chord_item(&mut self) {
        match self.current() {
            Some(TokenKind::Word) => self.parse_chord_pitch(),
            Some(TokenKind::CommandWord) => self.parse_command_music_item(),
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.skip_trivia();
                self.parse_scheme_datum();
            }
            Some(TokenKind::Shorthand) => self.bump(),
            Some(TokenKind::DoubleHyphen | TokenKind::DoubleUnderscore) => {
                self.skip_trivia();
                self.parse_music_item();
            }
            Some(TokenKind::Punct) => match self.current_punct_char() {
                Some('-' | '^' | '_') => {
                    self.skip_trivia();
                    self.parse_script_event();
                }
                // `=` and the marks after it are an octave check, which is not part of the
                // pitch's own octave.
                Some('~' | '(' | ')' | '[' | ']' | '=' | '\'' | ',') => self.bump(),
                _ => self.error_wrap_one("expected a pitch", vec![]),
            },
            _ => self.error_wrap_one("expected a pitch", vec![]),
        }
    }

    fn parse_chord_pitch(&mut self) {
        self.start_node(SyntaxKind::ChordPitch);
        self.bump(); // word
        while self.immediately_adjacent() && self.at_octave_mark() {
            self.bump();
        }
        // The forced and cautionary accidentals, `<f! e?>`.
        while self.immediately_adjacent() && (self.at_punct('!') || self.at_punct('?')) {
            self.bump();
        }
        // A string/fret number, e.g. `<c\3 e\2 g\1>`.
        if self.immediately_adjacent() && self.current() == Some(TokenKind::Shorthand) {
            self.bump();
        }
        self.finish_node();
    }

    /// A duration: an unsigned integer or a named long duration (`\breve`/`\longa`/`\maxima`),
    /// augmentation dots, and an optional `*n` or `*n/d` multiplier — consumed only when a duration
    /// is actually present; LilyPond's own "repeat the previous duration" rule is a semantic fact
    /// about the *value*, not the syntax, and is left to [`crate::music`].
    ///
    /// `pub(super)` because `modes.rs` reuses it for chord-mode and figure-mode durations, which
    /// attach the same way (to the whole chord/figure-group, not per pitch).
    pub(super) fn try_parse_duration(&mut self) {
        let starts_duration = self.current() == Some(TokenKind::Unsigned)
            || self.at_command("breve")
            || self.at_command("longa")
            || self.at_command("maxima");
        if !starts_duration {
            return;
        }
        self.start_node(SyntaxKind::Duration);
        self.bump();
        while self.immediately_adjacent() && self.at_punct('.') {
            self.bump();
        }
        if self.immediately_adjacent() && self.at_punct('*') {
            self.bump();
            if self.immediately_adjacent() && self.current() == Some(TokenKind::Unsigned) {
                self.bump();
                if self.immediately_adjacent() && self.at_punct('/') {
                    self.bump();
                    if self.immediately_adjacent() && self.current() == Some(TokenKind::Unsigned) {
                        self.bump();
                    }
                }
            }
        }
        self.finish_node();
    }

    // ---- postfix events ----

    /// A direction-prefixed postfix event: `-`/`^`/`_` followed by an articulation shorthand
    /// character, a bare command word, a string, or a `\markup` expression (arity-aware, via
    /// `markup.rs`, which is exactly what keeps `\bold "x" … \italic "y"` from one swallowing the
    /// other).
    fn parse_script_event(&mut self) {
        self.start_node(SyntaxKind::ScriptEvent);
        self.bump(); // direction
        if self.immediately_adjacent() {
            if self.at_command("markup") || self.at_command("markuplist") {
                self.parse_markup_expr();
            } else if self.at_command("tweak") {
                self.parse_tweak_stmt();
            } else if matches!(
                self.current(),
                Some(
                    TokenKind::CommandWord
                        | TokenKind::String
                        | TokenKind::Word
                        | TokenKind::Unsigned
                        | TokenKind::Punct
                        | TokenKind::Shorthand
                )
            ) {
                self.bump();
            }
        }
        self.finish_node();
    }

    // ---- repeats, tuplets ----

    fn parse_repeat_expr(&mut self) {
        self.start_node(SyntaxKind::RepeatExpr);
        self.bump(); // \repeat
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.bump(); // volta / unfold / percent / tremolo
        }
        self.skip_trivia();
        if self.current() == Some(TokenKind::Unsigned) {
            self.bump(); // count
        }
        self.parse_compound_music();
        self.skip_trivia();
        if self.at_command("alternative") {
            self.parse_alternative_expr();
        }
        self.finish_node();
    }

    fn parse_alternative_expr(&mut self) {
        self.start_node(SyntaxKind::AlternativeExpr);
        self.bump(); // \alternative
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
        self.parse_items_until_rbrace();
        self.exit();
        self.finish_node();
    }

    fn parse_tuplet_expr(&mut self) {
        self.start_node(SyntaxKind::TupletExpr);
        self.bump(); // \tuplet / \times
        self.skip_trivia();
        if self.current() == Some(TokenKind::Unsigned) {
            self.bump();
            self.skip_trivia();
            if self.at_punct('/') {
                self.bump();
                self.skip_trivia();
                if self.current() == Some(TokenKind::Unsigned) {
                    self.bump();
                }
            }
        }
        // `\tuplet 3/2 4 { … }`: the optional span duration that groups a long run into tuplets
        // of that length. A number, not a `Duration` node — it does not set the default duration.
        self.skip_trivia();
        if self.current() == Some(TokenKind::Unsigned) {
            self.bump();
            while self.immediately_adjacent() && self.at_punct('.') {
                self.bump();
            }
        }
        self.parse_compound_music();
        self.finish_node();
    }

    // ---- \new / \context, \relative / \absolute, grace notes ----

    fn parse_new_context_expr(&mut self) {
        self.start_node(SyntaxKind::NewContextExpr);
        self.bump(); // \new / \context
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.bump(); // context type
        }
        self.skip_trivia();
        if self.at_punct('=') {
            self.bump();
            self.parse_context_id();
            self.skip_trivia();
        }
        self.skip_trivia();
        if self.at_command("with") {
            self.parse_with_block();
        }
        self.parse_compound_music();
        self.finish_node();
    }

    fn parse_relative_or_absolute(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \relative / \absolute
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.parse_bare_pitch();
        }
        self.parse_compound_music();
        self.finish_node();
    }

    /// `\fixed <pitch> <music>` — the same shape as `\relative` with a mandatory pitch.
    fn parse_fixed_expr(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \fixed
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.parse_bare_pitch();
        }
        self.parse_compound_music();
        self.finish_node();
    }

    /// `\transpose <from> <to> <music>`. Both pitches are bare pitches, never durations, exactly
    /// as `\relative`'s starting pitch is.
    fn parse_transpose_expr(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \transpose
        for _ in 0..2 {
            self.skip_trivia();
            if self.current() == Some(TokenKind::Word) {
                self.parse_bare_pitch();
            }
        }
        self.parse_compound_music();
        self.finish_node();
    }

    /// `\tag`, `\keepWithTag` and `\removeWithTag`: a tag — an embedded Scheme symbol or list
    /// (`#'part`), a string, or a bare dotted/comma-separated symbol list (`violin.viola`) — and
    /// then the music it applies to.
    fn parse_tag_expr(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \tag / \keepWithTag / \removeWithTag
        self.skip_trivia();
        match self.current() {
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.parse_scheme_datum();
            }
            Some(TokenKind::String) => self.bump(),
            Some(TokenKind::Word) => {
                self.bump();
                while self.immediately_adjacent() && (self.at_punct('.') || self.at_punct(',')) {
                    self.bump();
                    if self.immediately_adjacent() && self.current() == Some(TokenKind::Word) {
                        self.bump();
                    }
                }
            }
            _ => {}
        }
        self.parse_compound_music();
        self.finish_node();
    }

    fn parse_grace_expr(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \grace / \acciaccatura / \appoggiatura
        self.parse_compound_music();
        self.finish_node();
    }

    fn parse_after_grace_expr(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump(); // \afterGrace
        self.parse_compound_music(); // the main event
        self.parse_compound_music(); // the grace music
        self.finish_node();
    }

    // ---- \clef / \key / \time / \tempo ----

    fn parse_clef_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        if matches!(self.current(), Some(TokenKind::Word | TokenKind::String)) {
            self.bump();
        }
        self.finish_node();
    }

    fn parse_key_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.parse_bare_pitch();
        }
        self.skip_trivia();
        if self.current() == Some(TokenKind::CommandWord) {
            self.bump(); // \major / \minor / …
        }
        self.finish_node();
    }

    /// `\transposition <pitch>`: a pitch argument, never a note of the music.
    fn parse_transposition_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.parse_bare_pitch();
        }
        self.finish_node();
    }

    fn parse_time_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        if self.current() == Some(TokenKind::Unsigned) {
            self.bump();
            self.skip_trivia();
            if self.at_punct('/') {
                self.bump();
                self.skip_trivia();
                if self.current() == Some(TokenKind::Unsigned) {
                    self.bump();
                }
            }
        }
        self.finish_node();
    }

    fn parse_tempo_stmt(&mut self) {
        self.start_node(SyntaxKind::MusicFunctionCall);
        self.bump();
        self.skip_trivia();
        if self.current() == Some(TokenKind::String) {
            self.bump();
            self.skip_trivia();
        } else if self.at_command("markup") || self.at_command("markuplist") {
            self.parse_markup_expr();
            self.skip_trivia();
        }
        if self.current() == Some(TokenKind::Unsigned) {
            self.bump();
            self.skip_trivia();
            while self.at_punct('.') {
                self.bump();
                self.skip_trivia();
            }
            if self.at_punct('=') {
                self.bump();
                self.skip_trivia();
                if self.current() == Some(TokenKind::Unsigned) {
                    self.bump();
                }
            }
        }
        self.finish_node();
    }

    // ---- \override / \set / \unset / \revert / \tweak / \once ----

    /// `Grob.property` or `Context.nested.path` — a dotted chain of words.
    pub(super) fn parse_property_path(&mut self) {
        self.start_node(SyntaxKind::PropertyPath);
        self.skip_trivia();
        if self.current() == Some(TokenKind::Word) {
            self.bump();
            loop {
                self.skip_trivia();
                if !self.at_punct('.') {
                    break;
                }
                self.bump();
                self.skip_trivia();
                if self.current() == Some(TokenKind::Word) {
                    self.bump();
                } else {
                    break;
                }
            }
        } else {
            self.error_wrap_one("expected a property path", vec![TokenKind::Word]);
        }
        self.finish_node();
    }

    fn parse_override_stmt(&mut self) {
        self.start_node(SyntaxKind::OverrideStmt);
        self.bump(); // \override
        self.parse_property_path();
        self.skip_trivia();
        if self.at_punct('=') {
            self.bump();
            self.parse_value();
        } else {
            self.error_wrap_one("expected '='", vec![]);
        }
        self.finish_node();
    }

    fn parse_set_stmt(&mut self) {
        self.start_node(SyntaxKind::SetStmt);
        self.bump(); // \set
        self.parse_property_path();
        self.skip_trivia();
        if self.at_punct('=') {
            self.bump();
            self.parse_value();
        } else {
            self.error_wrap_one("expected '='", vec![]);
        }
        self.finish_node();
    }

    fn parse_unset_stmt(&mut self) {
        self.start_node(SyntaxKind::UnsetStmt);
        self.bump(); // \unset
        self.parse_property_path();
        self.finish_node();
    }

    fn parse_revert_stmt(&mut self) {
        self.start_node(SyntaxKind::RevertStmt);
        self.bump(); // \revert
        self.parse_property_path();
        self.finish_node();
    }

    pub(super) fn parse_tweak_stmt(&mut self) {
        self.start_node(SyntaxKind::TweakStmt);
        self.bump(); // \tweak — no '=' between the property and the value, unlike \override/\set
        self.parse_property_path();
        self.parse_value();
        self.finish_node();
    }

    fn parse_once_modifier(&mut self) {
        self.start_node(SyntaxKind::OnceModifier);
        self.bump(); // \once
        self.skip_trivia();
        if self.at_command("override") {
            self.parse_override_stmt();
        } else if self.at_command("set") {
            self.parse_set_stmt();
        } else if self.current() == Some(TokenKind::CommandWord) {
            // `\once` takes any music. A statement or a bare command stays inside it; music with a
            // body of its own, `\once \new …`, follows it as the next item, as `\once { … }` does.
            if !self.at_music_valued_command() && !self.at_command("markup") {
                self.parse_command_music_item();
            }
        } else if self.at_eof()
            || matches!(
                self.current(),
                Some(TokenKind::RBrace | TokenKind::RDoubleAngle)
            )
        {
            self.unclosed("a statement after '\\once'", vec![]);
        }
        self.finish_node();
    }
}
