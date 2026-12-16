// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`parse`], [`Parse`], and the [`Parser`] core every other module in `crate::parser` extends
//! with `impl<'a> Parser<'a>` blocks of their own.
//!
//! **Owns**: the token lookahead buffer (raw tokens, trivia included, each paired with the
//! lexer's mode depth immediately after it was produced — see [`Parser::depth_after`] for why),
//! and the primitive move: [`Parser::bump`] and friends.

use std::collections::VecDeque;

use lilycore::text::Text;

use crate::builtins::BuiltinDb;
use crate::lexer::{Lexer, Token, TokenKind};
use crate::syntax::builder::TreeBuilder;
use crate::syntax::green::GreenNode;
use crate::syntax::kind::SyntaxKind;
use crate::syntax::red::SyntaxNode;

use super::recovery::SyntaxError;

/// A parser is never allowed to recurse past this many nested compound-music/markup-list frames.
///
/// Real music does not nest anywhere near this deep; adversarial input (a proptest case, or a
/// hostile file) can construct `{` repeated thousands of times, and unbounded recursion there is
/// a stack-overflow denial of service, not merely an ugly tree — the same class of hazard
/// `crate::lexer::scheme`'s datum-skipper is deliberately iterative to avoid. Past this depth, the
/// parser stops recursing and instead treats the opening delimiter as ordinary recovered content,
/// which keeps the whole file's tree well-formed and keeps `parse` a total function of its input.
pub(super) const MAX_RECURSION_DEPTH: u32 = 128;

/// A guard against runaway diagnostic production on truly pathological input (a proptest case
/// that is mostly noise). This is *not* the mechanism that keeps ordinary cascading failure
/// bounded — that is the recovery design itself (one diagnostic per bad token or per unclosed
/// construct, never a diagnostic per token that *follows* the damage) — this is a hard backstop
/// so that even an adversarial worst case cannot make `SyntaxError` collection itself
/// quadratic-looking in a test report.
pub(super) const MAX_ERRORS: usize = 10_000;

/// The parser's mutable state: the lexer, its lookahead buffer, the tree under construction, and
/// the errors collected so far.
///
/// Every grammar production in `crate::parser` is a method on this type, split across
/// `music.rs`/`structure.rs`/`markup.rs`/`modes.rs`/`recovery.rs` by what it builds.
pub(super) struct Parser<'a> {
    lexer: Lexer<'a>,
    /// Raw tokens already pulled from the lexer but not yet attached to the tree, each paired
    /// with [`Lexer::mode_depth`] as it stood immediately after that token was produced.
    ///
    /// The depth is captured at pull time, not at consume time, because it is a property of how
    /// many tokens have been *lexed* so far, not of how many the parser has decided to attach to
    /// the tree — buffering tokens for lookahead must not change what "the mode depth after this
    /// token" means. This is exactly what lets [`Parser::parse_scheme_datum`] in `modes.rs` find
    /// the end of a Scheme datum by depth alone, without re-deriving `crate::lexer::mode`'s own
    /// bookkeeping.
    buf: VecDeque<(Token, usize)>,
    builder: TreeBuilder,
    errors: Vec<SyntaxError>,
    recursion: u32,
    /// The lexer's mode depth as of the token most recently *attached* to the tree — as opposed
    /// to [`Lexer::mode_depth`], which reflects everything pulled into `buf` so far, including
    /// tokens only peeked, not yet consumed. `1` (the bottom `LilyPond` frame) before anything has
    /// been attached, which is correct: nothing has opened a further mode yet.
    last_consumed_depth: usize,
    /// The builtin database this parse resolves markup-command arity against, if one was given.
    ///
    /// `None` on the [`parse`] entry point kept for backward compatibility — see
    /// [`super::markup::Parser::markup_arity`] for what that means for a command this parse has no
    /// database to check: the honest zero-argument fallback, never a guess, exactly as it was
    /// before this field existed.
    db: Option<&'a BuiltinDb>,
}

impl<'a> Parser<'a> {
    pub(super) fn new(text: &'a Text, db: Option<&'a BuiltinDb>) -> Self {
        Self {
            lexer: Lexer::new(text),
            buf: VecDeque::new(),
            builder: TreeBuilder::new(),
            errors: Vec::new(),
            recursion: 0,
            last_consumed_depth: 1,
            db,
        }
    }

    /// The builtin database this parse resolves markup-command arity against, if any.
    pub(super) fn builtins(&self) -> Option<&'a BuiltinDb> {
        self.db
    }

    // ---- lookahead ----

    /// Ensure `buf` holds at least `index + 1` raw tokens (or as many as the lexer has left).
    fn ensure(&mut self, index: usize) {
        while self.buf.len() <= index {
            let Some(token) = self.lexer.next_token() else {
                break;
            };
            let depth = self.lexer.mode_depth();
            self.buf.push_back((token, depth));
        }
    }

    /// The index into `buf` of the `n`th token that is not trivia, pulling more input as needed.
    /// `None` once the lexer is exhausted before finding it.
    pub(super) fn sig_index(&mut self, n: usize) -> Option<usize> {
        let mut seen = 0usize;
        let mut i = 0usize;
        loop {
            self.ensure(i);
            let (token, _) = self.buf.get(i)?;
            if !token.kind.is_trivia() {
                if seen == n {
                    return Some(i);
                }
                seen += 1;
            }
            i += 1;
        }
    }

    /// The kind of the `n`th significant (non-trivia) token ahead, or `None` at end of input.
    pub(super) fn nth(&mut self, n: usize) -> Option<TokenKind> {
        let index = self.sig_index(n)?;
        self.buf.get(index).map(|(token, _)| token.kind)
    }

    /// The current significant token's kind, or `None` at end of input.
    pub(super) fn current(&mut self) -> Option<TokenKind> {
        self.nth(0)
    }

    /// Whether no significant token remains.
    pub(super) fn at_eof(&mut self) -> bool {
        self.sig_index(0).is_none()
    }

    /// The exact source text of the `n`th significant token ahead, or `""` at end of input.
    pub(super) fn nth_text(&mut self, n: usize) -> &str {
        let Some(index) = self.sig_index(n) else {
            return "";
        };
        let Some((token, _)) = self.buf.get(index) else {
            return "";
        };
        let range: std::ops::Range<usize> = token.range.into();
        &self.lexer.source()[range]
    }

    /// The current significant token's exact source text, or `""` at end of input.
    pub(super) fn current_text(&mut self) -> &str {
        self.nth_text(0)
    }

    /// [`Parser::current_text`], owned — for a caller that needs to remember it across a
    /// subsequent [`Parser::bump`] (which invalidates any borrow tied to the buffer).
    pub(super) fn current_text_owned(&mut self) -> String {
        self.current_text().to_owned()
    }

    /// The range and exact source text of the raw (possibly-trivia) token at `buf[index]`.
    /// `index` must already have been established to exist, e.g. via [`Parser::sig_index`].
    pub(super) fn raw_range_and_text(&self, index: usize) -> (lilycore::span::TextRange, &str) {
        let Some((token, _)) = self.buf.get(index) else {
            return (self.end_of_input_range(), "");
        };
        let range: std::ops::Range<usize> = token.range.into();
        (token.range, &self.lexer.source()[range])
    }

    /// An empty range at the end of everything lexed so far — the position to attribute an
    /// "expected X, found end of input" diagnostic to.
    pub(super) fn end_of_input_range(&self) -> lilycore::span::TextRange {
        let end = lilycore::span::TextSize::from_usize(self.lexer.source().len())
            .unwrap_or(lilycore::span::TextSize::MAX);
        lilycore::span::TextRange::empty(end)
    }

    /// The byte offset the current significant token starts at, or the end of input. Used only
    /// as a forward-progress guard: every grammar production is written to always consume at
    /// least one token when one is available, but comparing this before and after a call is a
    /// cheap, mechanical backstop against a future defect turning that guarantee into an infinite
    /// loop, rather than trusting the invariant silently.
    pub(super) fn byte_pos(&mut self) -> u32 {
        match self.sig_index(0) {
            Some(index) => self.raw_range_and_text(index).0.start().to_u32(),
            None => self.end_of_input_range().start().to_u32(),
        }
    }

    /// Whether the current significant token is a [`TokenKind::CommandWord`] spelled `\name`
    /// (the leading backslash is implicit — pass the bare command name).
    pub(super) fn at_command(&mut self, name: &str) -> bool {
        self.current() == Some(TokenKind::CommandWord)
            && self.current_text_after_backslash() == name
    }

    /// [`Parser::current_text`] with a leading `\` stripped, for comparing a
    /// [`TokenKind::CommandWord`] against a bare keyword spelling.
    fn current_text_after_backslash(&mut self) -> &str {
        let text = self.current_text();
        text.strip_prefix('\\').unwrap_or(text)
    }

    /// The current significant token's first character — meaningful for a one-character
    /// [`TokenKind::Punct`], but total for any token.
    pub(super) fn current_punct_char(&mut self) -> Option<char> {
        self.current_text().chars().next()
    }

    /// Whether the current significant token is a [`TokenKind::Punct`] spelled exactly the one
    /// character `c`.
    pub(super) fn at_punct(&mut self, c: char) -> bool {
        self.current() == Some(TokenKind::Punct) && self.current_punct_char() == Some(c)
    }

    /// Whether no trivia sits between the token last attached to the tree and the next
    /// significant token — used only where the grammar is genuinely whitespace-sensitive (chord
    /// mode's modifier chain, `docs/LILYPOND-GRAMMAR.md` §6, "chord ... modifiers lex inside
    /// their own modes"): `c:m7.9 d:7` must not read `d` as one more modifier of the first chord.
    pub(super) fn immediately_adjacent(&mut self) -> bool {
        self.ensure(0);
        self.buf
            .front()
            .is_some_and(|(token, _)| !token.kind.is_trivia())
    }

    /// The mode depth as of the token most recently attached to the tree — see
    /// [`Parser::last_consumed_depth`]. Used by [`Parser::parse_scheme_datum`] (`modes.rs`) to
    /// know what depth counts as "outside the datum this call started reading": capture this
    /// before consuming the opening delimiter, then keep consuming while the depth after each
    /// further token remains greater than the captured value.
    pub(super) fn current_depth(&self) -> usize {
        self.last_consumed_depth
    }

    // ---- tree construction ----

    pub(super) fn start_node(&mut self, kind: SyntaxKind) {
        self.builder.start_node(kind);
    }

    pub(super) fn finish_node(&mut self) {
        self.builder.finish_node();
    }

    /// Attach every leading trivia token to the node currently under construction, without
    /// consuming the next significant token.
    pub(super) fn skip_trivia(&mut self) {
        loop {
            self.ensure(0);
            let Some((token, depth)) = self.buf.front().copied() else {
                return;
            };
            if !token.kind.is_trivia() {
                return;
            }
            self.buf.pop_front();
            // A trivia token can still be a lex-level error — an unterminated `%{`/`#|` comment
            // that swallows the rest of the file is trivia (ADR-0001: it round-trips regardless),
            // but `crate::error::LexError`'s own documentation is explicit that surfacing it as a
            // diagnostic is this layer's job, not the lexer's. Every other error-shaped token
            // (`UnterminatedString`, `UnrecognizedSchemeExtendedSymbol`, …) is *not* trivia and so
            // reaches a grammar production's own dispatch instead, where it already falls through
            // to `error_wrap_one` — this is the one place that path does not run.
            if token.kind.is_error() {
                let range = token.range;
                self.push_error(SyntaxError::new(
                    range,
                    lex_error_message(token.kind),
                    vec![],
                ));
            }
            self.attach(token, depth);
        }
    }

    /// Attach the next significant token (and any leading trivia) to the node currently under
    /// construction. A no-op at end of input.
    pub(super) fn bump(&mut self) {
        self.skip_trivia();
        self.ensure(0);
        let Some((token, depth)) = self.buf.pop_front() else {
            return;
        };
        self.attach(token, depth);
    }

    fn attach(&mut self, token: Token, depth_after: usize) {
        let range: std::ops::Range<usize> = token.range.into();
        let text = &self.lexer.source()[range];
        self.builder.token(SyntaxKind::from(token.kind), text);
        self.last_consumed_depth = depth_after;
    }

    // ---- errors ----

    /// Record one [`SyntaxError`], subject to [`MAX_ERRORS`] and to not repeating the identical
    /// span back to back — see `recovery.rs` for the bounded-diagnostic-count contract this
    /// implements.
    pub(super) fn push_error(&mut self, error: SyntaxError) {
        if self.errors.len() >= MAX_ERRORS {
            return;
        }
        if self
            .errors
            .last()
            .is_some_and(|previous| previous.range == error.range)
        {
            return;
        }
        self.errors.push(error);
    }

    pub(super) fn recursion_guard(&mut self) -> bool {
        self.recursion < MAX_RECURSION_DEPTH
    }

    pub(super) fn enter(&mut self) {
        self.recursion += 1;
    }

    pub(super) fn exit(&mut self) {
        self.recursion = self.recursion.saturating_sub(1);
    }

    pub(super) fn finish(self) -> Parse {
        let green = self.builder.finish();
        Parse {
            green,
            errors: self.errors,
        }
    }
}

/// The result of [`parse`]: the resulting tree, and every [`SyntaxError`] recovery produced along
/// the way.
///
/// `parse` always returns a value — there is no `Result`-returning failure mode, because a parser
/// that cannot fail to produce *something* is the entire point of error recovery (AC-4's "no
/// panics" is satisfied by construction here, not by a `Result` a caller might unwrap).
///
/// # What incremental reparsing needs beyond `syntax`/`errors`/`ok`
///
/// [`Parse::syntax`] returns the root [`SyntaxNode`], and that root's own [`SyntaxNode::children`]
/// **is** the stable top-level-construct index incremental reparsing needs to replace one
/// construct's subtree without rebuilding the whole file: every top-level production in
/// `structure.rs` performs exactly one `start_node`/`finish_node` pair directly under
/// [`SyntaxKind::SourceFile`], so the root's direct child nodes, in order, are precisely "which
/// green subtree corresponds to which top-level construct" — no parallel bookkeeping is maintained
/// (or needed) alongside the tree to answer that question. [`Parse::top_level`] is a documented,
/// discoverable name for exactly this view, not a new structural guarantee beyond it.
///
/// `Clone` is cheap and exists for [`crate::db`]: [`GreenNode`] clones an [`Arc`](std::sync::Arc)
/// (ADR-0001) and `errors` is typically a handful of entries, so `AnalysisHost`'s per-file memo
/// cache and `Snapshot`'s point-in-time copy of it can both hold a `Parse` by value without
/// re-parsing or re-wrapping it in an `Arc` of their own.
#[derive(Debug, Clone)]
pub struct Parse {
    green: GreenNode,
    errors: Vec<SyntaxError>,
}

impl Parse {
    /// Builds a [`Parse`] directly from a green tree and an error list, bypassing
    /// [`crate::parser::parse`]. `pub(super)` rather than `pub(crate)`: only
    /// `crate::parser::reentry` (the incremental-reparse bridge) needs it, to hand
    /// `crate::incremental` a [`Parse`] for a single reentrant construct and, separately, for the
    /// final tree-splicing step's own reconstructed root — `Parse`'s public contract stays
    /// `syntax`/`errors`/`ok`/`top_level`, not construction from parts, for every other consumer.
    pub(super) fn from_parts(green: GreenNode, errors: Vec<SyntaxError>) -> Self {
        Self { green, errors }
    }

    /// The parsed tree, rooted at [`SyntaxKind::SourceFile`].
    #[must_use]
    pub fn syntax(&self) -> SyntaxNode {
        SyntaxNode::new_root(self.green.clone())
    }

    /// Every recovery diagnostic produced while parsing, in source order.
    #[must_use]
    pub fn errors(&self) -> &[SyntaxError] {
        &self.errors
    }

    /// Whether parsing produced no [`SyntaxError`]s at all.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.errors.is_empty()
    }

    /// The direct child nodes of the root, in source order — one per top-level construct
    /// (`\version`, an assignment, `\score`, a bare music expression, …). See this type's
    /// documentation for why this is sufficient for reuse-on-edit without further bookkeeping.
    #[must_use]
    pub fn top_level(&self) -> Vec<SyntaxNode> {
        self.syntax().children().collect()
    }
}

/// A short message for an error-shaped trivia token — see [`Parser::skip_trivia`].
fn lex_error_message(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::UnterminatedBlockComment => {
            "unterminated block comment: no matching '%}' before end of input"
        }
        TokenKind::UnterminatedSchemeBlockComment => {
            "unterminated Scheme block comment: no matching '|#' before end of input"
        }
        _ => "unterminated construct",
    }
}

/// Parse `text` into a [`Parse`]: a real, grammar-shaped [`SyntaxNode`] tree plus every
/// [`SyntaxError`] recovery needed along the way.
///
/// Never fails, never panics on any input `text` can represent — see the module documentation's
/// *Error recovery* section for the shape of that guarantee, and `tests/no_panic.rs` for the
/// property test proving it over the whole fixture corpus, adversarial mutations of it, and
/// 10,000+ cases of arbitrary bytes.
///
/// # Examples
///
/// ```
/// use lilycore::text::Text;
/// use lilyparse::parser::parse;
///
/// let text = Text::from_str("{ c4 d4 e4 f4 }").expect("valid text");
/// let result = parse(&text);
/// assert!(result.ok());
/// let root = result.syntax();
/// assert_eq!(root.text(), "{ c4 d4 e4 f4 }"); // ADR-0001's round-trip guarantee, over a real tree
///
/// // A real, grammar-shaped tree, not a flat token dump: the source file's one top-level
/// // construct is a `SequentialMusic` node, and walking into it finds four `NoteEvent`s.
/// let sequence = result.top_level().into_iter().next().expect("one top-level construct");
/// assert_eq!(format!("{:?}", sequence.kind()), "SequentialMusic");
/// let notes: Vec<_> = sequence
///     .children()
///     .filter(|child| format!("{:?}", child.kind()) == "NoteEvent")
///     .collect();
/// assert_eq!(notes.len(), 4);
/// assert_eq!(notes[0].text(), "c4");
/// ```
#[must_use]
pub fn parse(text: &Text) -> Parse {
    parse_with_builtins(text, None)
}

/// [`parse`], additionally resolving markup-command arity against `db` where one is given —
/// `\bold`'s arity is looked up in [`BuiltinDb::markup_command`] rather than guessed, so the
/// markup-command grammar production consumes exactly the real, extracted number of markup
/// arguments instead of a corpus-scoped guess (see `parser::markup::Parser::markup_arity`,
/// crate-private).
///
/// `db: None` behaves exactly as [`parse`] always has: every markup command's arity is `0`, the
/// same honest fallback `docs/LILYPOND-GRAMMAR.md` §7 established before this database existed —
/// never a guess, and never a regression for a caller that has no database to hand (`parse`'s own
/// callers: every example, bench and test that needs none). A caller that has resolved a
/// [`BuiltinDb`] for the file's declared `\version` should pass it here instead of calling
/// [`parse`].
#[must_use]
pub fn parse_with_builtins(text: &Text, db: Option<&BuiltinDb>) -> Parse {
    let mut parser = Parser::new(text, db);
    parser.start_node(SyntaxKind::SourceFile);
    parser.parse_source_file();
    parser.finish_node();
    parser.finish()
}
