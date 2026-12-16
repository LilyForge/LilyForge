// SPDX-License-Identifier: MIT OR Apache-2.0

//! The lexer's own error type.
//!
//! **Owns**: [`LexError`], the positional record of a problem the lexer itself detected.
//!
//! **Does not own**: turning a [`LexError`] into a [`lilycore::diagnostic::Diagnostic`]. This crate
//! is too low-level to know what [`Severity`](lilycore::diagnostic::Severity) or message is
//! appropriate for a given error in its surrounding grammar context — that judgement belongs to the
//! parser and the semantic layer. A [`LexError`] is positional data for them to interpret, never a
//! user-facing message in its own right.

use lilycore::span::TextSize;

/// A problem the lexer detected while tokenising.
///
/// **A lex error does not stop lexing.** [`crate::lexer::Lexer`] emits an error token (a
/// `TokenKind` variant such as `UnterminatedString`) covering the unterminated region up to the
/// point recovery is possible (usually end of input) and continues; there is nothing else to do
/// at this layer. Each variant here carries the offset where the problem was *detected* (not
/// necessarily where the offending construct started), matching where a caret in a real
/// `lilypond` diagnostic would land for the analogous case (`docs/LILYPOND-GRAMMAR.md` §6).
///
/// # Panics
///
/// None. Every field here is data; there is no operation on this type that can fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum LexError {
    /// A LilyPond-mode or Scheme-mode string was still open at end of input.
    ///
    /// `docs/LILYPOND-GRAMMAR.md` §5.2, §6 ("An unterminated string at end of file"): real
    /// LilyPond reports `EOF found inside string` at exactly this offset.
    #[error("unterminated string at {at}")]
    UnterminatedString {
        /// Where end of input was reached while still inside the string.
        at: TextSize,
    },
    /// A `%{ … %}` or `#| … |#` comment was still open at end of input.
    ///
    /// `docs/LILYPOND-GRAMMAR.md` §6 ("An unclosed block comment at end of file"): real LilyPond
    /// reports `EOF found inside a comment`.
    #[error("unterminated comment at {at}")]
    UnterminatedComment {
        /// Where end of input was reached while still inside the comment.
        at: TextSize,
    },
    /// A Scheme datum (`#( …`, `$( …`, or a `#{ …` sandwich) was still open at end of input.
    ///
    /// `docs/LILYPOND-GRAMMAR.md` §6 ("An unclosed Scheme region at end of file"): real LilyPond's
    /// embedded Guile reports `unexpected end of input while searching for: )`.
    #[error("unterminated embedded Scheme region at {at}")]
    UnterminatedScheme {
        /// Where end of input was reached while still inside the Scheme region.
        at: TextSize,
    },
    /// A byte sequence that is not valid UTF-8 was encountered.
    ///
    /// **Provably unreachable from [`crate::lexer::Lexer::next_token`].** `Lexer::new` takes a
    /// `&lilycore::text::Text`, and `Text`'s only constructors
    /// ([`Text::from_str`](lilycore::text::Text::from_str),
    /// [`Text::from_bytes`](lilycore::text::Text::from_bytes)) already reject invalid UTF-8 at
    /// construction time, returning [`CoreError::InvalidUtf8`](lilycore::error::CoreError::InvalidUtf8)
    /// before a `Text` value can even exist. This variant exists so that `LexError`'s shape
    /// matches this document's stated boundary precisely (`docs/LILYPOND-GRAMMAR.md` §4.2's BOM
    /// note makes the analogous case for `TokenKind::Bom`) and so that a future caller which did
    /// somehow construct a `Lexer` over raw, unchecked bytes — none exists today — has a variant
    /// to report through. See the crate rustdoc's *Error handling* section for the layering this
    /// records.
    #[error("invalid UTF-8 at byte {at}")]
    InvalidUtf8 {
        /// The byte offset of the first invalid byte.
        at: TextSize,
    },
}

impl LexError {
    /// The offset at which this error was detected.
    #[must_use]
    pub const fn at(self) -> TextSize {
        match self {
            Self::UnterminatedString { at }
            | Self::UnterminatedComment { at }
            | Self::UnterminatedScheme { at }
            | Self::InvalidUtf8 { at } => at,
        }
    }
}
