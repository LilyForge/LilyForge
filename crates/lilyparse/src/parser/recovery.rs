// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`SyntaxError`], and the recovery primitives every grammar production in `music.rs`/
//! `structure.rs`/`markup.rs`/`modes.rs` calls rather than reimplementing: wrapping one bad token
//! in an [`SyntaxKind::ErrorNode`], and recognising the small, fixed set of tokens that mean "this
//! sequence is unclosed — stop, do not swallow this" (`docs/LILYPOND-GRAMMAR.md`).
//!
//! # Two recovery shapes
//!
//! 1. **Token-level, forgiving.** A token that cannot start anything the current production
//!    recognises, but is not itself evidence that an *enclosing* construct is unclosed (a stray
//!    `@`, an unrecognised single character): [`Parser::error_wrap_one`] wraps exactly that token
//!    in one [`SyntaxKind::ErrorNode`], records one [`SyntaxError`], and the caller's loop
//!    continues — reproducing real LilyPond's "three separate warnings, compilation proceeds" shape
//!    for `{ c4 d4 @@@ e4 f4 }`.
//! 2. **Construct-level, silent.** A token that is itself the start of a *different* top-level
//!    construct ([`Parser::at_top_level_sync`]) reached while a sequence is still open: the
//!    sequence records **one** diagnostic ("expected `}`, found …") and returns *without*
//!    consuming that token, so the caller that actually owns it — the top-level driver loop — is
//!    the one to parse it next. This is what turns real LilyPond's four-diagnostic cascade for
//!    `music = { c4 d4 e4` followed by `\score { \music }` into LilyForge's single, accurate one.

use crate::lexer::TokenKind;
use lilycore::span::TextRange;

use super::driver::Parser;
use crate::syntax::kind::SyntaxKind;

/// A problem [`crate::parser::parse`]'s recovery noticed: positional data only, per this crate's
/// documented boundary with [`lilycore::diagnostic::Diagnostic`] — severity, wording and a stable
/// code are [`crate::diagnostics`]' concern, informed by semantic context the parser does not have.
///
/// # Converting to a [`lilycore::diagnostic::Diagnostic`]
///
/// A consumer with a [`lilycore::id::FileId`] for the file this came from does:
///
/// ```
/// use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
/// use lilycore::id::FileId;
/// use lilycore::span::Span;
/// use lilyparse::parser::SyntaxError;
///
/// # fn convert(error: &SyntaxError, file: FileId) -> Diagnostic {
/// Diagnostic::builder(DiagnosticCode::new(CodeProducer::LilyParse, 1), Severity::Error)
///     .message(error.message.clone())
///     .primary(Span::new(file, error.range))
///     .source(DiagnosticSource::LilyParse)
///     .build()
///     .expect("every required field was supplied")
/// # }
/// ```
///
/// The real catalogue of `LP` codes, and which one applies to which [`SyntaxError`] shape, is
/// [`crate::diagnostics`]' job — the parser does not assign one itself (this doctest's
/// `DiagnosticCode` is a placeholder, not a real catalogue entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyntaxError {
    /// Where the problem is.
    pub range: TextRange,
    /// What went wrong, in one sentence naming the particular.
    pub message: String,
    /// What the grammar would have accepted here, when that is meaningfully enumerable; empty
    /// otherwise (a stray token has no useful "expected" list beyond "not this").
    pub expected: Vec<TokenKind>,
}

impl SyntaxError {
    #[must_use]
    pub(super) fn new(
        range: TextRange,
        message: impl Into<String>,
        expected: Vec<TokenKind>,
    ) -> Self {
        Self {
            range,
            message: message.into(),
            expected,
        }
    }
}

/// The command words that can start a new top-level construct — the top-level synchronisation set,
/// without the leading backslash (compared against [`Parser::current_text`] after stripping it, via
/// [`Parser::at_command`]).
const TOP_LEVEL_SYNC_COMMANDS: &[&str] = &[
    "score", "book", "bookpart", "header", "layout", "paper", "version", "include", "language",
];

impl Parser<'_> {
    /// Whether the current significant token is one this crate treats as "the start of a new
    /// top-level construct reached while a sequence was still open" — the construct-level recovery
    /// signal. An identifier assignment (`word = …`) counts too, since
    /// `docs/LILYPOND- GRAMMAR.md`'s own sync set names it explicitly.
    pub(super) fn at_top_level_sync(&mut self) -> bool {
        if self.at_eof() {
            return true;
        }
        if TOP_LEVEL_SYNC_COMMANDS
            .iter()
            .any(|name| self.at_command(name))
        {
            return true;
        }
        self.current() == Some(TokenKind::Word) && self.nth(1) == Some(TokenKind::Punct) && {
            let next_text = self.nth_text(1);
            next_text == "="
        }
    }

    /// Record that a construct starting the grammar expected `expected_desc` (closed by
    /// `closer_desc`) was never closed: found end of input or a top-level-sync token instead.
    /// Exactly **one** diagnostic, at the current position (or, at end of input, at the end of what
    /// has been consumed so far) — the bounded, non-cascading shape.
    pub(super) fn unclosed(&mut self, closer_desc: &str, expected: Vec<TokenKind>) {
        self.skip_trivia();
        let (range, found) = self.current_position_and_description();
        let message = format!("expected {closer_desc} to close this construct, found {found}");
        self.push_error(SyntaxError::new(range, message, expected));
    }

    /// Wrap exactly one token — the current significant one, with its leading trivia flushed to
    /// the enclosing node first — in a [`SyntaxKind::ErrorNode`], and record one [`SyntaxError`]
    /// naming it. A no-op at end of input (there is no token left to wrap).
    pub(super) fn error_wrap_one(&mut self, why: &str, expected: Vec<TokenKind>) {
        self.skip_trivia();
        if self.at_eof() {
            return;
        }
        let (range, found) = self.current_position_and_description();
        self.start_node(SyntaxKind::ErrorNode);
        self.bump();
        self.finish_node();
        self.push_error(SyntaxError::new(
            range,
            format!("{why}, found {found}"),
            expected,
        ));
    }

    /// The current significant token's range and a short human description of it, or an empty
    /// range at the end of everything consumed so far and `"end of input"`.
    fn current_position_and_description(&mut self) -> (TextRange, String) {
        if let Some(index) = self.sig_index(0) {
            let (range, text) = self.raw_range_and_text(index);
            let description = if text.is_empty() {
                "an empty token".to_owned()
            } else if text.len() > 24 {
                // A char boundary, not a byte offset: truncating at a fixed byte count risks
                // slicing through a multi-byte character (verified by `tests/no_panic.rs`'s
                // proptest, which found exactly this on an astral-plane-character input).
                let boundary = (0..=24)
                    .rev()
                    .find(|&i| text.is_char_boundary(i))
                    .unwrap_or(0);
                format!("`{}…`", &text[..boundary])
            } else {
                format!("`{text}`")
            };
            (range, description)
        } else {
            (self.end_of_input_range(), "end of input".to_owned())
        }
    }
}
