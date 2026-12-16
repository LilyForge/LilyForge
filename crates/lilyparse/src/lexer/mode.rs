// SPDX-License-Identifier: MIT OR Apache-2.0

//! The mode stack: `docs/LILYPOND-GRAMMAR.md` §1–2 made executable.
//!
//! **Owns**: [`Mode`] and the push/pop discipline `Lexer` drives it with.
//!
//! # A stack, not a variable
//!
//! Entering `\markup { \bold { \italic "x" } }` pushes [`Mode::Markup`] and stays there through
//! the nested braces; entering `#( … )` from inside `Markup` pushes [`Mode::Scheme`] on top of
//! it; a matched `#{ … #}` inside that pushes and pops [`Mode::LilyInScheme`]. Popping restores
//! the enclosing mode's rules, including its comment rule — a single mode *variable* cannot
//! express "the comment rule after this `}` is whatever it was three frames ago."
//!
//! # Why `LilyPond`, `Chords`, `Lyrics`, `Markup`, `Figures`, and `Drums` share one scanning path
//!
//! `docs/LILYPOND-GRAMMAR.md` §1's transition table shows identical entry/exit/comment/nesting
//! behaviour for all six — the only difference between them is which grammar rule (the parser's
//! job) a [`crate::lexer::TokenKind::Word`] is checked against afterward (a note name, a chord
//! modifier, a drum name, a lyric syllable, a markup command). [`crate::lexer::Lexer`] therefore
//! drives all six through the same scanning function and uses the `Mode` variant only to record
//! which one is active, for a consumer that wants to know (`SyntaxNode`'s node kind, in the parser)
//! — never to change how a byte is tokenised.

/// The lexer's current lexical mode, and — for [`Mode::Scheme`] — the state a single frame needs
/// to know when its datum is complete (§2, the "reads exactly one datum" rule).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Top-level source, and any music expression nested in `{ … }` / `<< … >>`.
    /// `docs/LILYPOND-GRAMMAR.md` §1.1 collapses the document's `LilyPond` and `Notes` rows into
    /// this one variant: nothing lexically distinguishes them.
    LilyPond,
    /// `\chordmode { … }` / `\chords { … }`.
    Chords,
    /// `\lyricmode { … }` / `\addlyrics { … }`.
    Lyrics,
    /// `\markup` / `\markuplist`, and a markup command's markup-typed argument.
    Markup,
    /// `\figuremode { … }`.
    Figures,
    /// `\drummode { … }`.
    Drums,
    /// Inside an open, unescaped `"` reached from a LilyPond-like mode.
    String,
    /// Inside an open Scheme datum read, opened by `#(`, `$(`, a bare `#`/`$` before an atom, or
    /// re-entered after a [`Mode::LilyInScheme`] sandwich closes.
    ///
    /// `paren_depth` is this frame's **own** nesting: it starts at `1` when the frame was opened
    /// by `#(`/`$(` (the paren itself is "already open"), or `0` when opened by a bare `#`/`$`
    /// awaiting a single atom or a prefixed datum. It increments on every further `(`/`#(` read
    /// while this frame is current (a nested list or vector) and decrements on every `)`. The
    /// frame is complete — and pops — the instant a full datum has been read at `paren_depth ==
    /// 0`: either a `)` that brought the depth from `1` to `0`, or a non-prefix atom/string/char/
    /// bool/sandwich read while depth was already `0`. See `crate::lexer::scheme`.
    Scheme {
        /// This frame's own open-paren count. See the variant documentation.
        paren_depth: u32,
    },
    /// Inside an open, unescaped `"` reached while [`Mode::Scheme`] was on top — Guile's own
    /// string reader, not [`Mode::String`]'s LilyPond escape table (§5.2).
    SchemeString,
    /// Inside a `#{ … #}` sandwich, reached from an open [`Mode::Scheme`] frame (finding 3). Its
    /// content is lexed exactly as [`Mode::LilyPond`] would be, and may itself open further
    /// `Mode::Scheme` frames — this is how `fixtures/scheme/nested-three-levels.ly`'s three-level
    /// nesting works.
    LilyInScheme,
}

impl Mode {
    /// Whether a `Word` token in this mode should be interpreted note-mode-generically by
    /// whatever consumes this crate's tokens next (`docs/LILYPOND-GRAMMAR.md` §5.3, finding 5).
    ///
    /// This crate does not itself interpret words at all — see the module documentation — but
    /// records the question here as the one place the parser needs to ask it, rather than each of
    /// its call sites re-deriving "which modes have note-mode-shaped words" from this table.
    #[must_use]
    pub const fn is_lily_like(self) -> bool {
        matches!(
            self,
            Self::LilyPond
                | Self::Chords
                | Self::Lyrics
                | Self::Markup
                | Self::Figures
                | Self::Drums
        )
    }
}

/// The lexer's mode stack. Never empty: the bottom frame is always [`Mode::LilyPond`].
#[derive(Debug, Clone)]
pub struct ModeStack {
    frames: Vec<Mode>,
}

impl ModeStack {
    /// A fresh stack, positioned at top-level [`Mode::LilyPond`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            frames: vec![Mode::LilyPond],
        }
    }

    /// The mode currently in effect.
    #[must_use]
    pub fn current(&self) -> Mode {
        // The stack is never empty: `new` seeds one frame and `pop` refuses to remove the last.
        self.frames.last().copied().unwrap_or(Mode::LilyPond)
    }

    /// Push a new mode on top.
    pub fn push(&mut self, mode: Mode) {
        self.frames.push(mode);
    }

    /// Pop the top frame, returning to whatever was beneath it.
    ///
    /// A pop with only the bottom `LilyPond` frame left is a no-op: an excess `}` in real LilyPond
    /// is a syntax error for the parser to report, not something this lexer can detect on its own
    /// (it has no brace-matching state beyond the mode stack itself, and a mode stack of depth one
    /// is not evidence of a missing open — top-level source legitimately has no enclosing brace).
    /// Never panics, per this crate's no-panic contract.
    pub fn pop(&mut self) {
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    /// Replace the top frame in place — used only by [`Mode::Scheme`]'s paren-depth bookkeeping,
    /// where the frame's identity does not change, only its depth counter.
    pub fn set_current(&mut self, mode: Mode) {
        if let Some(top) = self.frames.last_mut() {
            *top = mode;
        }
    }

    /// How many frames are open. Always at least one.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.frames.len()
    }
}

impl Default for ModeStack {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_fresh_stack_starts_at_top_level_lilypond() {
        let stack = ModeStack::new();
        assert_eq!(stack.current(), Mode::LilyPond);
        assert_eq!(stack.depth(), 1);
    }

    #[test]
    fn push_and_pop_restore_the_enclosing_mode() {
        let mut stack = ModeStack::new();
        stack.push(Mode::Markup);
        stack.push(Mode::Scheme { paren_depth: 1 });
        assert_eq!(stack.current(), Mode::Scheme { paren_depth: 1 });
        stack.pop();
        assert_eq!(stack.current(), Mode::Markup);
        stack.pop();
        assert_eq!(stack.current(), Mode::LilyPond);
    }

    #[test]
    fn popping_the_last_frame_is_a_no_op() {
        let mut stack = ModeStack::new();
        stack.pop();
        stack.pop();
        assert_eq!(stack.current(), Mode::LilyPond);
        assert_eq!(stack.depth(), 1);
    }

    #[test]
    fn set_current_updates_paren_depth_without_changing_stack_depth() {
        let mut stack = ModeStack::new();
        stack.push(Mode::Scheme { paren_depth: 1 });
        stack.set_current(Mode::Scheme { paren_depth: 2 });
        assert_eq!(stack.current(), Mode::Scheme { paren_depth: 2 });
        assert_eq!(stack.depth(), 2);
    }
}
