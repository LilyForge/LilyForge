// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`TokenKind`] and [`Token`]: the lexer's output vocabulary.
//!
//! **Owns**: every lexical token `Lexer` can produce, trivia included (ADR-0001 requires trivia
//! to round-trip, so it is first-class here, not bolted on).
//!
//! # Why most punctuation shares one `Punct` kind
//!
//! A finer-grained enum — a distinct variant per `-`, `^`, `_`, `'`, `,`, `!`, `?`, `:`, `=`, `<`,
//! `>`, `(`, `)`, `~`, `|`, `.`, `*`, `/` — was considered and rejected. The character itself is
//! always recoverable from the token's source range (`SyntaxToken::text`), so a dedicated variant
//! buys nothing for *reading* a token; what a dedicated variant would buy is letting a `match` on
//! `TokenKind` alone answer "is this a direction prefix?" or "is this a chord separator?" —
//! questions `docs/LILYPOND-GRAMMAR.md` §5.4 and §6 ("a markup command whose arity makes a
//! following note ambiguous with a markup argument") establish are answered by **grammatical
//! position**, not by the character alone. Baking a guess into the lexer here would be exactly the
//! kind of premature, unevidenced special-casing `docs/LILYPOND-GRAMMAR.md`'s verification method
//! exists to rule out. The parser, which has grammatical position, disambiguates.
//!
//! **What does get its own variant**: every case where the *lexer itself* makes a maximal-munch
//! decision that would otherwise be invisible from the text alone — `<<` vs. two `<` tokens, `--`
//! vs. two `-` tokens, `\\` vs. two `\` — and every case `docs/LILYPOND-GRAMMAR.md` cites specific
//! evidence for (the six findings and their pathological cases).

use lilycore::span::TextRange;

/// Every lexical token [`crate::lexer::Lexer`] can produce, including trivia.
///
/// See the module documentation for why most single-character punctuation shares
/// [`TokenKind::Punct`] rather than each having its own variant, and
/// `docs/LILYPOND-GRAMMAR.md` §4 for the evidence behind every other variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    // ---- Trivia (§4.2) — round-tripped, never discarded. ----
    /// A maximal run of ASCII whitespace (`docs/LILYPOND-GRAMMAR.md` §4.1: the ASCII set only,
    /// deliberately not `char::is_whitespace`).
    Whitespace,
    /// `%` to end of line.
    LineComment,
    /// `%{` … the first `%}`. Does not nest (finding 1).
    BlockComment,
    /// A `%{` with no matching `%}` before end of input.
    UnterminatedBlockComment,
    /// `;` to end of line, inside Scheme.
    SchemeLineComment,
    /// `#|` … matching `|#`, inside Scheme. **Nests** (finding 2) — the reverse of
    /// [`TokenKind::BlockComment`].
    SchemeBlockComment,
    /// A `#|` with no matching `|#` before end of input.
    UnterminatedSchemeBlockComment,
    /// `#;` followed by exactly one elided datum, both as one trivia token (finding 4).
    SchemeDatumComment,
    /// A leading byte-order mark.
    ///
    /// **Unreachable from [`crate::lexer::Lexer::next_token`]** in current use: `Lexer::new` takes
    /// a `&lilycore::text::Text`, which has already stripped and reported any leading BOM before
    /// the lexer ever sees the content (`lilycore::text::Text::has_bom`). See
    /// `docs/LILYPOND-GRAMMAR.md` §4.2. Declared here for `SyntaxKind` completeness.
    Bom,

    // ---- Words and literals (§4.1, §5.3, §5.4) ----
    /// A generic word: one letter (Unicode-alphabetic), then any run of letters, `_`, or `-`.
    /// Never decomposed into pitch class, note name, or anything else — see finding 5. Digits are
    /// never part of a word, in any position (`docs/LILYPOND-GRAMMAR.md` §4.1's identifier-charset
    /// correction).
    Word,
    /// `\` followed immediately by a [`TokenKind::Word`]-shaped run. Covers `\foo`, `\café`,
    /// `\my-var`.
    CommandWord,
    /// `\` followed by exactly one character that is **not** word-start-eligible: a digit
    /// (`\1`, a string-number event), an underscore (`\_`), or one of the fixed spanner
    /// shorthands (`\<`, `\>`, `\!`, `\(`, `\)`, `\\|` variants). `docs/LILYPOND-GRAMMAR.md` §5.4.
    Shorthand,
    /// A maximal run of ASCII digits.
    Unsigned,
    /// A LilyPond-mode string, `"…"`, closed by an unescaped `"`. Escape decoding is not this
    /// crate's job (§5.2); the token's text is the raw source between and including the quotes.
    String,
    /// A LilyPond-mode string with no closing `"` before end of input.
    UnterminatedString,

    // ---- Punctuation shared by every LilyPond-like mode (Notes/Chords/Lyrics/Markup/Figures/Drums) ----
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `<<`
    LDoubleAngle,
    /// `>>`
    RDoubleAngle,
    /// `--`, a lyric hyphen when it appears in `Lyrics` mode; lexed identically (maximal munch of
    /// two adjacent `-`) in every mode, per the module documentation's disambiguation-by-position
    /// principle.
    DoubleHyphen,
    /// `__`, a lyric extender; lexed the same way as [`TokenKind::DoubleHyphen`].
    DoubleUnderscore,
    /// `\\`, the voice separator inside `<< … >>`.
    VoiceSeparator,
    /// Every other single ASCII punctuation character not covered above: `(` `)` `<` `>` `~` `|`
    /// `.` `*` `/` `'` `,` `!` `?` `:` `-` `^` `_` `=` and any stray byte that does not start a
    /// word, a number, a string, or a recognised multi-character token. See the module
    /// documentation for why this is one kind rather than one per character.
    Punct,

    // ---- Scheme entry, from a LilyPond-like mode (§4.4) ----
    /// `#(` or `$(` — opens a Scheme list read. Two characters; the paren is included because the
    /// lexer's own mode-stack accounting treats it as opening depth 1 immediately (see
    /// `crate::lexer::mode`).
    SchemeOpenList,
    /// A bare `#` or `$` immediately before a non-`(` Scheme datum (`#t`, `#3.5`, `#'sym`, …).
    SchemeOpenAtom,
    /// `#{` — opens the LilyPond-in-Scheme sandwich. Recognised **only** when the lexer is
    /// already mid-datum inside an open [`crate::lexer::mode::Mode::Scheme`] frame — finding 3,
    /// `docs/LILYPOND-GRAMMAR.md` §3.
    SchemeSandwichOpen,
    /// `#}` — closes the sandwich, returning to the enclosing Scheme frame.
    SchemeSandwichClose,
    /// A bare `#{` reached with no enclosing open Scheme datum (paren depth zero) — the case
    /// finding 3 shows real LilyPond rejects. Guile's own reader intercepts this as its
    /// `#{ … }#`-shaped extended-symbol syntax rather than recognising LilyPond's sandwich; this
    /// crate does not attempt to replicate Guile's exact symbol-escaping algorithm (see
    /// `crate::lexer::scheme`'s module documentation for the reasoning), but does replicate its
    /// externally observable shape: scan for a literal `}#` or end of input, and produce one
    /// token spanning it, so that lexing makes forward progress and the region round-trips.
    UnrecognizedSchemeExtendedSymbol,

    // ---- Inside an open Scheme datum (§4.4, finding 4) ----
    /// `(` inside Scheme — opens a nested list, incrementing the enclosing
    /// [`crate::lexer::mode::Mode::Scheme`] frame's paren depth.
    SchemeLParen,
    /// `)` inside Scheme — closes a list, decrementing paren depth; if depth reaches zero, this
    /// closes the *whole* datum and the `Scheme` frame pops.
    SchemeRParen,
    /// `#(` used as a **vector** literal while already inside Scheme (as opposed to
    /// [`TokenKind::SchemeOpenList`]'s use of the same two characters to *enter* Scheme from a
    /// LilyPond-like mode) — same paren-depth accounting as [`TokenKind::SchemeLParen`].
    SchemeVectorOpen,
    /// `'`, the quote reader-shorthand. Does not itself complete a datum; the next datum read is
    /// its argument.
    SchemeQuote,
    /// `` ` ``, quasiquote. As [`TokenKind::SchemeQuote`].
    SchemeQuasiquote,
    /// `,`, unquote. As [`TokenKind::SchemeQuote`].
    SchemeUnquote,
    /// `,@`, unquote-splicing. As [`TokenKind::SchemeQuote`].
    SchemeUnquoteSplicing,
    /// `#t`, `#f`, `#true`, or `#false`.
    SchemeBool,
    /// `#\` followed by one atomic character payload — a single character (`#\)`, `#\(`, `#\#`),
    /// or a named form (`#\space`, `#\newline`, …), read as one Scheme-reader-aware unit so that a
    /// delimiter-shaped payload never desynchronises paren-depth accounting (finding 4).
    SchemeChar,
    /// A Scheme-mode string, read by the Scheme sub-lexer's own (stricter, Guile-native) escape
    /// handling — never [`TokenKind::String`]'s LilyPond-mode escape table (§5.2's trap).
    SchemeString,
    /// A Scheme-mode string with no closing `"` before end of input.
    UnterminatedSchemeString,
    /// A generic run of Scheme symbol/number-constituent characters — a symbol, an integer, a
    /// float, a ratio, or any other Scheme atom this crate does not attempt to classify further
    /// (that classification is Guile's, at evaluation time, per ADR-0002).
    SchemeAtom,

    /// A byte that starts nothing recognised in the current mode. Carries its own one-byte range;
    /// the lexer still advances past it and keeps going (never panics, never stalls).
    Error,
}

impl TokenKind {
    /// Whether this kind is trivia: preserved by the tree (ADR-0001) but skipped by anything that
    /// only cares about grammatically significant tokens.
    #[must_use]
    pub const fn is_trivia(self) -> bool {
        matches!(
            self,
            Self::Whitespace
                | Self::LineComment
                | Self::BlockComment
                | Self::UnterminatedBlockComment
                | Self::SchemeLineComment
                | Self::SchemeBlockComment
                | Self::UnterminatedSchemeBlockComment
                | Self::SchemeDatumComment
                | Self::Bom
        )
    }

    /// Whether this kind represents a lexical error: an unterminated construct, an unrecognised
    /// byte, or Guile's own bare-`#{` rejection.
    #[must_use]
    pub const fn is_error(self) -> bool {
        matches!(
            self,
            Self::UnterminatedBlockComment
                | Self::UnterminatedSchemeBlockComment
                | Self::UnterminatedString
                | Self::UnterminatedSchemeString
                | Self::UnrecognizedSchemeExtendedSymbol
                | Self::Error
        )
    }
}

/// One token: its kind and its byte range in the source.
///
/// Carries `TextRange`, not `Span` — a `Span` additionally needs a `FileId`, which is a
/// `lilyproject`/`lilycore::vfs` concept this crate's core lexing has no reason to know about; the
/// caller (the parser, and `lilyls`) attaches the `FileId` when it turns a `TextRange` into a
/// `Span` for a `Diagnostic`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Token {
    /// What kind of token this is.
    pub kind: TokenKind,
    /// Its byte range in the source `Text` the lexer was constructed from.
    pub range: TextRange,
}

impl Token {
    /// A token of `kind` covering `range`.
    #[must_use]
    pub const fn new(kind: TokenKind, range: TextRange) -> Self {
        Self { kind, range }
    }
}
