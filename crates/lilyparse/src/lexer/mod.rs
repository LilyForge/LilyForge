// SPDX-License-Identifier: MIT OR Apache-2.0

//! The mode-stack lexer: `docs/LILYPOND-GRAMMAR.md` made into code.
//!
//! **Owns**: [`Lexer`], [`Token`], [`TokenKind`], [`mode::Mode`] and its stack.
//!
//! # Layering: what this module decides, and what it deliberately does not
//!
//! This lexer decides **where one token ends and the next begins**, and **which mode is active**
//! at any position — nothing more. It never decomposes a note-mode word into pitch and octave
//! (finding 5), never validates a music function's argument count (`docs/LILYPOND-GRAMMAR.md` §7),
//! and — per the realisation documented on [`mode::Mode`] — never even distinguishes a
//! `Markup`-mode word from an ordinary one at the [`TokenKind`] level, because nothing this crate
//! is asked to prove depends on that distinction: every probe behind
//! `docs/LILYPOND-GRAMMAR.md` produces the identical token shape (`Word` then `Unsigned`, say)
//! whether or not a bare (non-`{ … }`) markup argument is lexically "inside markup mode". Given
//! that, this lexer only pushes [`mode::Mode::Markup`]/`Lyrics`/`Chords`/`Drums`/`Figures` when the
//! mode-switching command is **immediately followed by `{`** — the one case where the region's
//! extent is lexically unambiguous, bounded by the matching `}`. A bare markup/lyric/chord
//! argument with no braces is lexed in whatever mode was already active; `docs/LILYPOND-GRAMMAR.md`
//! §7's "variable-arity problem" already establishes that resolving a bare argument's true extent
//! in general requires grammar (and sometimes Scheme execution) this crate does not have — pushing
//! a mode that could never be correctly popped again would be a worse approximation than not
//! pushing one at all.
//!
//! # No allocation in the hot path
//!
//! [`Lexer::new`] borrows `text`'s content with zero allocation whenever the underlying
//! [`lilycore::text::Text`] happens to be one contiguous rope chunk — the common case for any file
//! small enough that nobody has been actively editing deep inside it since it was last
//! defragmented. When it is not (`Text` is a rope; nothing prevents more than one chunk), `new`
//! performs **one** allocation, concatenating the chunks into an owned buffer, and every subsequent
//! [`Lexer::next_token`] call is then allocation-free regardless. This is the one exception to "no
//! allocation in the hot path", and it is justified: it happens at most once per lex, not once per
//! token, and every token thereafter borrows a slice of that buffer rather than copying.

pub mod mode;
mod scheme;
mod strings;

use std::borrow::Cow;

use lilycore::span::TextSize;
use lilycore::text::Text;

pub use mode::Mode;

/// Every lexical token [`Lexer`] can produce, including trivia. See `crate::lexer::token` — this
/// re-export exists so that callers write `lilyparse::lexer::TokenKind`, not
/// `lilyparse::lexer::token::TokenKind`.
pub mod token;
pub use token::{Token, TokenKind};

/// The commands that switch into a bracketed sub-mode when immediately followed by `{` — see the
/// module documentation for why only the braced form is recognised.
///
/// # `figures`, not just `figuremode`
///
/// This list was once found incomplete while implementing the parser: `\figures { … }` compiles
/// under real LilyPond 2.26.0 exactly like `\figuremode { … }` — verified empirically
/// (`LANG=C LC_ALL=C lilypond -dno-point-and-click` on a probe using `\figures`, and cross-checked
/// against `fixtures/syntax/figuremode.ly`, which already used the `\figures` spelling) — and
/// `scm/lily/ly-syntax-constructors.scm`'s alias table is where real LilyPond declares `figures` as
/// `figuremode`'s short name, the same relationship `chords`/`chordmode` already have in this list.
/// Only the long form was copied at first; the gap is fixed here rather than left for the parser to
/// work around with a special case.
const MODE_SWITCH_COMMANDS: &[(&str, Mode)] = &[
    ("markup", Mode::Markup),
    ("markuplist", Mode::Markup),
    ("lyricmode", Mode::Lyrics),
    ("addlyrics", Mode::Lyrics),
    ("lyricsto", Mode::Lyrics),
    ("chordmode", Mode::Chords),
    ("chords", Mode::Chords),
    ("drummode", Mode::Drums),
    ("figuremode", Mode::Figures),
    ("figures", Mode::Figures),
];

/// The mode-stack lexer.
///
/// Borrows its source and yields [`Token`]s with no allocation per token (see the module
/// documentation for the one, one-time exception). Never panics, on any input — see
/// `docs/LILYPOND-GRAMMAR.md` §1 and this module's proptest coverage.
#[derive(Debug, Clone)]
pub struct Lexer<'a> {
    source: Cow<'a, str>,
    pos: usize,
    modes: mode::ModeStack,
    /// Set by a [`TokenKind::CommandWord`] whose text names a mode-switching command; consumed —
    /// applied or discarded — by the very next non-trivia token, per the module documentation.
    pending_mode: Option<Mode>,
}

impl<'a> Lexer<'a> {
    /// A lexer over `text`.
    #[must_use]
    pub fn new(text: &'a Text) -> Self {
        let mut chunks = text.chunks();
        let source = match (chunks.next(), chunks.next()) {
            (None, _) => Cow::Borrowed(""),
            (Some(only), None) => Cow::Borrowed(only),
            (Some(first), Some(second)) => {
                let mut owned = String::with_capacity(text.len().to_usize());
                owned.push_str(first);
                owned.push_str(second);
                for chunk in chunks {
                    owned.push_str(chunk);
                }
                Cow::Owned(owned)
            }
        };
        Self {
            source,
            pos: 0,
            modes: mode::ModeStack::new(),
            pending_mode: None,
        }
    }

    /// The full source text this lexer was constructed over.
    ///
    /// Lets a caller slice a [`Token`]'s range into real text (`&lexer.source()[token.range]`)
    /// without a further allocation, using [`TextRange`](lilycore::span::TextRange)'s
    /// `Into<std::ops::Range<usize>>` conversion.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// The mode currently in effect. Exposed for tests and for a caller (the parser) that wants to
    /// know what the lexer's state is between tokens, e.g. to attach a mode to a node it is
    /// building.
    #[must_use]
    pub fn current_mode(&self) -> Mode {
        self.modes.current()
    }

    /// How many mode frames are open. Always at least one (`docs/LILYPOND-GRAMMAR.md` §6, "an
    /// unclosed Scheme region/comment/string at end of file"): a value greater than one after
    /// [`Lexer::next_token`] has returned `None` (end of input) means the file ended with
    /// something still open — a `#( …` never closed, a `\markup {` never closed, and so on. This
    /// crate does not attach that condition to a single [`Token`]'s range the way it does for an
    /// unterminated string or comment (there is no one token to blame for "the rest of the file was
    /// inside an open construct"); a caller that wants a
    /// [`UnterminatedScheme`](crate::error::LexError::UnterminatedScheme)-shaped diagnostic for
    /// this case constructs one itself from wherever it tracked the opening position, which this
    /// crate does not retain past the frame's own lifetime.
    #[must_use]
    pub fn mode_depth(&self) -> usize {
        self.modes.depth()
    }

    fn at_eof(&self) -> bool {
        self.pos >= self.source.len()
    }

    fn rest(&self) -> &str {
        &self.source[self.pos..]
    }

    fn text_size(pos: usize) -> TextSize {
        TextSize::from_usize(pos).unwrap_or(TextSize::MAX)
    }

    fn make(&mut self, kind: TokenKind, start: usize, end: usize) -> Token {
        self.pos = end;
        let range = lilycore::span::TextRange::new(Self::text_size(start), Self::text_size(end))
            .unwrap_or_else(|_| lilycore::span::TextRange::empty(Self::text_size(start)));
        Token::new(kind, range)
    }

    /// Produce the next token, or `None` at end of input.
    ///
    /// # Panics
    ///
    /// None, on any input — see the crate's no-panic proptest coverage
    /// (`crates/lilyparse/tests/no_panic.rs`).
    pub fn next_token(&mut self) -> Option<Token> {
        if self.at_eof() {
            return None;
        }
        let token = match self.modes.current() {
            Mode::String => self.scan_lily_string(),
            Mode::SchemeString => self.scan_scheme_string(),
            Mode::Scheme { .. } => self.scan_scheme_mode(),
            Mode::LilyInScheme => self.scan_lily_like(true),
            _ => self.scan_lily_like(false),
        };
        Some(token)
    }

    // ---- LilyPond-like modes (LilyPond, Chords, Lyrics, Markup, Figures, Drums, LilyInScheme) ----

    fn scan_lily_like(&mut self, in_sandwich: bool) -> Token {
        let start = self.pos;
        let Some(ch) = self.rest().chars().next() else {
            // Unreachable via `next_token`'s `at_eof` guard, but total regardless.
            return self.make(TokenKind::Error, start, start);
        };

        if in_sandwich && self.rest().starts_with("#}") {
            self.modes.pop();
            let token = self.make(TokenKind::SchemeSandwichClose, start, start + 2);
            // Closing the sandwich completes the enclosing `Scheme` frame's current datum if (and
            // only if) that frame is back at paren depth zero — see `scan_scheme_mode`'s doc
            // comment on `pop_scheme_if_datum_complete` for why this is always safe to call here.
            self.pop_scheme_if_datum_complete();
            return token;
        }

        if ch.is_ascii_whitespace() {
            let end = self.ascii_whitespace_end(start);
            return self.make(TokenKind::Whitespace, start, end);
        }

        if ch == '%' {
            return self.scan_lily_comment(start);
        }

        if ch == '"' {
            return self.scan_lily_string_inline(start);
        }

        if ch == '\\' {
            return self.scan_command_or_shorthand(start);
        }

        if ch == '#' || ch == '$' {
            return self.enter_scheme(start, ch);
        }

        if self.rest().starts_with("<<") {
            self.push_brace_like_mode();
            return self.make(TokenKind::LDoubleAngle, start, start + 2);
        }
        if self.rest().starts_with(">>") {
            self.modes.pop();
            self.pending_mode = None;
            return self.make(TokenKind::RDoubleAngle, start, start + 2);
        }
        if self.rest().starts_with("--") {
            self.pending_mode = None;
            return self.make(TokenKind::DoubleHyphen, start, start + 2);
        }
        if self.rest().starts_with("__") {
            self.pending_mode = None;
            return self.make(TokenKind::DoubleUnderscore, start, start + 2);
        }
        if self.rest().starts_with("\\\\") {
            self.pending_mode = None;
            return self.make(TokenKind::VoiceSeparator, start, start + 2);
        }

        if ch == '{' {
            self.push_brace_like_mode();
            return self.make(TokenKind::LBrace, start, start + 1);
        }
        if ch == '}' {
            self.modes.pop();
            self.pending_mode = None;
            return self.make(TokenKind::RBrace, start, start + 1);
        }

        if ch.is_ascii_digit() {
            let end = self.digit_run_end(start);
            self.pending_mode = None;
            return self.make(TokenKind::Unsigned, start, end);
        }

        if is_word_start(ch) {
            let end = if matches!(self.modes.current(), Mode::Lyrics) {
                lyric_word_end(&self.source, start)
            } else {
                word_end(&self.source, start)
            };
            self.pending_mode = None;
            return self.make(TokenKind::Word, start, end);
        }

        self.pending_mode = None;
        self.make(TokenKind::Punct, start, start + ch.len_utf8())
    }

    fn push_brace_like_mode(&mut self) {
        if let Some(mode) = self.pending_mode.take() {
            self.modes.push(mode);
        } else {
            self.modes.push(self.modes.current());
        }
    }

    fn ascii_whitespace_end(&self, start: usize) -> usize {
        let mut end = start;
        for (offset, ch) in self.source[start..].char_indices() {
            if ch.is_ascii_whitespace() {
                end = start + offset + ch.len_utf8();
            } else {
                break;
            }
        }
        end
    }

    fn digit_run_end(&self, start: usize) -> usize {
        let mut end = start;
        for (offset, ch) in self.source[start..].char_indices() {
            if ch.is_ascii_digit() {
                end = start + offset + ch.len_utf8();
            } else {
                break;
            }
        }
        end
    }

    fn scan_lily_comment(&mut self, start: usize) -> Token {
        if self.rest().starts_with("%{") {
            let (end, terminated) =
                scheme::block_comment_end(&self.source, start + 2, "%{", "%}", false);
            self.pending_mode = None;
            let kind = if terminated {
                TokenKind::BlockComment
            } else {
                TokenKind::UnterminatedBlockComment
            };
            return self.make(kind, start, end);
        }
        let end = self.source[start..]
            .find('\n')
            .map_or(self.source.len(), |offset| start + offset);
        self.pending_mode = None;
        self.make(TokenKind::LineComment, start, end)
    }

    fn scan_command_or_shorthand(&mut self, start: usize) -> Token {
        let after_backslash = start + 1;
        let Some(next) = self.source[after_backslash..].chars().next() else {
            self.pending_mode = None;
            return self.make(TokenKind::Shorthand, start, after_backslash);
        };

        if is_word_start(next) {
            let end = word_end(&self.source, after_backslash);
            let word = &self.source[after_backslash..end];
            let matched_mode = MODE_SWITCH_COMMANDS
                .iter()
                .find(|(name, _)| *name == word)
                .map(|(_, mode)| *mode);
            let token = self.make(TokenKind::CommandWord, start, end);
            self.pending_mode = matched_mode;
            return token;
        }

        if next.is_ascii_digit() {
            let end = self.digit_run_end(after_backslash);
            self.pending_mode = None;
            return self.make(TokenKind::Shorthand, start, end);
        }

        self.pending_mode = None;
        self.make(
            TokenKind::Shorthand,
            start,
            after_backslash + next.len_utf8(),
        )
    }

    fn scan_lily_string_inline(&mut self, start: usize) -> Token {
        // Pushed and popped within this single call — see `mode::Mode::String`'s documentation
        // for why a real multi-call mode transition is not needed for strings.
        self.modes.push(Mode::String);
        let (end, terminated) = strings::scan_quoted(&self.source, start);
        self.modes.pop();
        self.pending_mode = None;
        let kind = if terminated {
            TokenKind::String
        } else {
            TokenKind::UnterminatedString
        };
        self.make(kind, start, end)
    }

    // Only reachable if `next_token` dispatches to `Mode::String` directly, which this lexer
    // never leaves on the stack between calls (see `scan_lily_string_inline`). Kept as a safe,
    // total fallback rather than relying on that invariant never being violated by a future edit.
    fn scan_lily_string(&mut self) -> Token {
        let start = self.pos;
        let (end, terminated) = strings::scan_quoted(&self.source, start);
        self.modes.pop();
        let kind = if terminated {
            TokenKind::String
        } else {
            TokenKind::UnterminatedString
        };
        self.make(kind, start, end)
    }

    fn enter_scheme(&mut self, start: usize, marker: char) -> Token {
        self.pending_mode = None;
        let after_marker = start + marker.len_utf8();
        if self.source[after_marker..].starts_with('{') {
            // A bare `#{`/`${` reached directly from a LilyPond-like mode — not from inside an
            // already-open Scheme datum. Finding 3: real LilyPond never recognises this as the
            // sandwich (probes `f3b`, `f3c`, `f3e`, `f3g`); no `Mode::Scheme` frame is pushed at
            // all, matching that the attempt never establishes a normal Scheme read to begin
            // with. See `TokenKind::UnrecognizedSchemeExtendedSymbol`.
            let close_at = self.source[start..].find("}#");
            let end = close_at.map_or(self.source.len(), |offset| start + offset + 2);
            return self.make(TokenKind::UnrecognizedSchemeExtendedSymbol, start, end);
        }
        if self.source[after_marker..].starts_with('(') {
            self.modes.push(Mode::Scheme { paren_depth: 1 });
            return self.make(TokenKind::SchemeOpenList, start, after_marker + 1);
        }
        self.modes.push(Mode::Scheme { paren_depth: 0 });
        self.make(TokenKind::SchemeOpenAtom, start, after_marker)
    }

    // ---- Scheme mode (finding 4) ----

    fn scan_scheme_mode(&mut self) -> Token {
        if let Some(trivia) = self.scan_scheme_trivia() {
            return trivia;
        }
        self.scan_scheme_datum_token()
    }

    /// Whitespace, `;` line comment, `#| |#` block comment, or `#;` datum comment — the trivia
    /// [`Mode::Scheme`] recognises before every real token. `None` means the next thing in the
    /// source is a real, significant Scheme token.
    fn scan_scheme_trivia(&mut self) -> Option<Token> {
        let start = self.pos;
        let ch = self.rest().chars().next()?;
        if ch.is_ascii_whitespace() {
            let end = self.ascii_whitespace_end(start);
            return Some(self.make(TokenKind::Whitespace, start, end));
        }
        if ch == ';' {
            let end = self.source[start..]
                .find('\n')
                .map_or(self.source.len(), |offset| start + offset);
            return Some(self.make(TokenKind::SchemeLineComment, start, end));
        }
        if self.rest().starts_with("#|") {
            let (end, terminated) =
                scheme::block_comment_end(&self.source, start + 2, "#|", "|#", true);
            let kind = if terminated {
                TokenKind::SchemeBlockComment
            } else {
                TokenKind::UnterminatedSchemeBlockComment
            };
            return Some(self.make(kind, start, end));
        }
        if self.rest().starts_with("#;") {
            let end = scheme::skip_one_datum(&self.source, start + 2);
            return Some(self.make(TokenKind::SchemeDatumComment, start, end));
        }
        None
    }

    /// A real, significant Scheme-mode token — everything [`Lexer::scan_scheme_trivia`] did not
    /// already handle.
    fn scan_scheme_datum_token(&mut self) -> Token {
        let start = self.pos;
        let Some(ch) = self.rest().chars().next() else {
            return self.make(TokenKind::Error, start, start);
        };

        let Mode::Scheme { paren_depth } = self.modes.current() else {
            // Unreachable: `next_token` only calls this function when `Mode::Scheme` is current.
            return self.make(TokenKind::Error, start, start + ch.len_utf8());
        };

        if self.rest().starts_with("#{") {
            if paren_depth >= 1 {
                // Finding 3: recognised only mid-datum.
                self.modes.push(Mode::LilyInScheme);
                return self.make(TokenKind::SchemeSandwichOpen, start, start + 2);
            }
            // Bare `#{` at depth zero: real LilyPond rejects this (probes `f3b`/`f3c`/`f3e`/
            // `f3g`) because Guile's own reader intercepts it as its `#{ … }#`-shaped extended
            // symbol syntax before LilyPond's lexer gets a turn — see `TokenKind::UnrecognizedSchemeExtendedSymbol`'s
            // documentation for why this crate approximates that shape rather than replicating
            // Guile's exact algorithm.
            let close_at = self.source[start..].find("}#");
            let end = close_at.map_or(self.source.len(), |offset| start + offset + 2);
            let token = self.make(TokenKind::UnrecognizedSchemeExtendedSymbol, start, end);
            self.pop_scheme_if_datum_complete();
            return token;
        }

        if self.rest().starts_with("#(") {
            self.bump_scheme_depth(1);
            let token = self.make(TokenKind::SchemeVectorOpen, start, start + 2);
            return token;
        }
        if ch == '(' {
            self.bump_scheme_depth(1);
            return self.make(TokenKind::SchemeLParen, start, start + 1);
        }
        if ch == ')' {
            self.bump_scheme_depth(-1);
            let token = self.make(TokenKind::SchemeRParen, start, start + 1);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if ch == '\'' {
            return self.make(TokenKind::SchemeQuote, start, start + 1);
        }
        if ch == '`' {
            return self.make(TokenKind::SchemeQuasiquote, start, start + 1);
        }
        if ch == ',' {
            if self.source[start + 1..].starts_with('@') {
                return self.make(TokenKind::SchemeUnquoteSplicing, start, start + 2);
            }
            return self.make(TokenKind::SchemeUnquote, start, start + 1);
        }
        if ch == '"' {
            self.modes.push(Mode::SchemeString);
            let (end, terminated) = strings::scan_quoted(&self.source, start);
            self.modes.pop();
            let kind = if terminated {
                TokenKind::SchemeString
            } else {
                TokenKind::UnterminatedSchemeString
            };
            let token = self.make(kind, start, end);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if self.rest().starts_with("#\\") {
            let end = scheme::char_literal_end(&self.source, start + 2);
            let token = self.make(TokenKind::SchemeChar, start, end);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if self.rest().starts_with("#true") && atom_boundary(&self.source, start + 5) {
            let token = self.make(TokenKind::SchemeBool, start, start + 5);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if self.rest().starts_with("#false") && atom_boundary(&self.source, start + 6) {
            let token = self.make(TokenKind::SchemeBool, start, start + 6);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if self.rest().starts_with("#t") && atom_boundary(&self.source, start + 2) {
            let token = self.make(TokenKind::SchemeBool, start, start + 2);
            self.pop_scheme_if_datum_complete();
            return token;
        }
        if self.rest().starts_with("#f") && atom_boundary(&self.source, start + 2) {
            let token = self.make(TokenKind::SchemeBool, start, start + 2);
            self.pop_scheme_if_datum_complete();
            return token;
        }

        // A generic atom: symbol, number, or anything else Guile's reader would treat as one run
        // of non-delimiter characters (`#'`, `#,` and similar reader macros not covered above
        // fall through to here too, one character at a time, which is total and never panics even
        // though it does not assign them a more specific kind).
        let end = scheme::atom_end(&self.source, start).max(start + ch.len_utf8());
        let token = self.make(TokenKind::SchemeAtom, start, end);
        self.pop_scheme_if_datum_complete();
        token
    }

    fn bump_scheme_depth(&mut self, delta: i64) {
        if let Mode::Scheme { paren_depth } = self.modes.current() {
            let next = i64::from(paren_depth).saturating_add(delta).max(0);
            self.modes.set_current(Mode::Scheme {
                paren_depth: next.try_into().unwrap_or(u32::MAX),
            });
        }
    }

    /// Pop the current [`Mode::Scheme`] frame if its datum is now complete: paren depth is zero
    /// and the token just emitted was not itself an opening delimiter or a prefix shorthand.
    ///
    /// Called after every Scheme-mode token that *can* complete a datum (atoms, strings, chars,
    /// booleans, a `)` that closed the outermost list, the unrecognised-extended-symbol fallback,
    /// and a sandwich close returning control to this frame). Never called after an opening token
    /// or a quote-family prefix, which is what makes "depth zero" a correct completion signal
    /// rather than a false positive on, say, `'` alone.
    fn pop_scheme_if_datum_complete(&mut self) {
        if let Mode::Scheme { paren_depth: 0 } = self.modes.current() {
            self.modes.pop();
        }
    }

    fn scan_scheme_string(&mut self) -> Token {
        let start = self.pos;
        let (end, terminated) = strings::scan_quoted(&self.source, start);
        self.modes.pop();
        let kind = if terminated {
            TokenKind::SchemeString
        } else {
            TokenKind::UnterminatedSchemeString
        };
        let token = self.make(kind, start, end);
        self.pop_scheme_if_datum_complete();
        token
    }
}

/// Whether `pos` sits at an atom boundary in `source`: end of input, or a delimiter character.
/// Used to disambiguate `#t`/`#true` etc. from a longer symbol that merely starts with those
/// characters (`#truefoo` is one symbol, not `#true` followed by `foo`).
fn atom_boundary(source: &str, pos: usize) -> bool {
    source[pos..].chars().next().is_none_or(|ch| {
        matches!(
            ch,
            ' ' | '\t' | '\n' | '\r' | '(' | ')' | '"' | ';' | '\'' | '`' | ',' | '#'
        )
    })
}

/// Whether `ch` can start a [`TokenKind::Word`] — an ASCII letter, or **any** non-ASCII
/// character, regardless of its Unicode category.
///
/// `docs/LILYPOND-GRAMMAR.md` §4.1 verifies this is broader than "Unicode-alphabetic": the
/// astral-plane probe (U+1D11E MUSICAL SYMBOL G CLEF) is category `So` — a symbol, not a letter —
/// and real LilyPond accepts it as an identifier character regardless. This is consistent with a
/// byte-oriented lexer whose non-ASCII rule is simply "any high-bit-set byte", not a proper
/// Unicode categorisation, and this crate matches that observed behaviour rather than the
/// narrower, more "principled"-looking rule an unverified guess would have produced.
fn is_word_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || !ch.is_ascii()
}

/// Whether `ch` can continue a lyric-mode [`TokenKind::Word`] already started — everything
/// [`is_word_start`] accepts, plus `_` and `-`, but never an ASCII digit
/// (`docs/LILYPOND-GRAMMAR.md` §4.1's digit-exclusion finding).
fn is_word_continue(ch: char) -> bool {
    is_word_start(ch) || ch == '_' || ch == '-'
}

/// The end of a word or command name starting at `start` (which must satisfy [`is_word_start`]),
/// scanning the **whole** source string `source` from absolute offset `start`.
///
/// LilyPond's own rule is `{A}([-_]{A}|{A})*`: a `-` or `_` continues a word only when a letter
/// follows it. `my-var` is one word, but `d-.` is the note `d` and a staccato, `c--` is `c` and a
/// tenuto, and `x-- = { c4 }` is refused by LilyPond at the first `-` (probed against 2.26.0,
/// `docs/LILYPOND-GRAMMAR.md` §4.1). Taking every trailing hyphen into the word, as this function
/// once did, made the most common articulation in LilyPond source an unknown note name.
fn word_end(source: &str, start: usize) -> usize {
    let mut end = start;
    let mut chars = source[start..].char_indices().peekable();
    while let Some((offset, ch)) = chars.next() {
        let continues = if ch == '_' || ch == '-' {
            chars.peek().is_some_and(|(_, next)| is_word_start(*next))
        } else {
            is_word_start(ch)
        };
        if !continues {
            break;
        }
        end = start + offset + ch.len_utf8();
    }
    end
}

/// [`word_end`] in lyric mode, where a syllable keeps any trailing `-` or `_` it is written with.
fn lyric_word_end(source: &str, start: usize) -> usize {
    let mut end = start;
    for (offset, ch) in source[start..].char_indices() {
        if is_word_continue(ch) {
            end = start + offset + ch.len_utf8();
        } else {
            break;
        }
    }
    end
}

#[cfg(test)]
mod tests;
