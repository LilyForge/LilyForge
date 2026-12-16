// SPDX-License-Identifier: MIT OR Apache-2.0

//! Markup grammar: `\markup`/`\markuplist`, recursive markup-command application, arity- aware per
//! [`Parser::markup_arity`], nested markup, a bare string/word/number, and embedded Scheme wherever
//! a markup argument is expected.
//!
//! # Why `\bold "x" … \italic "y"` does not swallow the wrong thing
//!
//! `docs/LILYPOND-GRAMMAR.md` names this the case that proves it: `\bold`'s arity is *known* (one
//! markup argument) rather than inferred from what follows, so
//! [`Parser::parse_markup_command_call`] consumes exactly that many calls to
//! [`Parser::parse_one_markup`] and then stops — the next token, whatever it is, is parsed as the
//! next independent item by whichever loop called this command in the first place. A parser that
//! instead tried to guess "how much markup follows `\bold`" from indentation or a following brace
//! would be exactly the kind of heuristic ADR-0002 forbids.

use crate::lexer::TokenKind;
use crate::syntax::kind::SyntaxKind;

use super::driver::Parser;

/// The markup commands whose argument is a score block rather than markup.
const SCORE_COMMANDS: &[&str] = &["score", "score-lines"];

impl Parser<'_> {
    /// `\markup …` or `\markuplist …`: the command word, then exactly one markup expression.
    pub(super) fn parse_markup_expr(&mut self) {
        self.start_node(SyntaxKind::MarkupExpr);
        self.bump(); // \markup / \markuplist
        self.parse_one_markup();
        self.finish_node();
    }

    /// One markup expression: a braced list, a command application, a bare string/word/number, or
    /// an embedded Scheme datum. Guarded by the shared recursion budget
    /// (`super::driver::MAX_RECURSION_DEPTH`) on every call, not only at `{ … }` boundaries,
    /// because a chain of unary commands (`\bold \bold \bold …`) recurses just as deeply as
    /// nested braces do without ever opening one.
    pub(super) fn parse_one_markup(&mut self) {
        self.skip_trivia();
        if !self.recursion_guard() {
            self.error_wrap_one("nesting too deep", vec![]);
            return;
        }
        self.enter();
        match self.current() {
            Some(TokenKind::LBrace) => self.parse_markup_list(),
            Some(TokenKind::CommandWord) => self.parse_markup_command_call(),
            Some(TokenKind::SchemeOpenList | TokenKind::SchemeOpenAtom) => {
                self.parse_scheme_datum();
            }
            // A bare leaf — a word, string or number is an ordinary markup argument; a bare
            // `Punct`/`Shorthand` is ordinary prose punctuation carried directly by markup text —
            // `justified-lines { A paragraph … lines. }` ends a sentence with a `.` token, lexed
            // separately from the word before it exactly as `docs/LILYPOND-GRAMMAR.md` §4.1
            // requires (a period is never word-continuing). Accepting it as ordinary markup
            // content, not an error, is what keeps prose readable inside a markup block.
            Some(
                TokenKind::String
                | TokenKind::Word
                | TokenKind::Unsigned
                | TokenKind::Punct
                | TokenKind::Shorthand,
            ) => self.bump(),
            _ => self.error_wrap_one("expected a markup expression", vec![]),
        }
        self.exit();
    }

    fn parse_markup_list(&mut self) {
        self.start_node(SyntaxKind::MarkupList);
        self.bump(); // '{'
        loop {
            self.skip_trivia();
            if self.current() == Some(TokenKind::RBrace) {
                self.bump();
                break;
            } else if self.at_eof() || self.at_markup_recovery_boundary() {
                self.unclosed("'}'", vec![TokenKind::RBrace]);
                break;
            }
            self.parse_one_markup();
        }
        self.finish_node();
    }

    /// Structural keywords such as `\score` are also valid markup commands. They are recovery
    /// boundaries only when the markup namespace does not recognise them.
    fn at_markup_recovery_boundary(&mut self) -> bool {
        if !self.at_top_level_sync() {
            return false;
        }
        let raw = self.current_text_owned();
        self.builtins()
            .is_none_or(|db| db.markup_command(raw.trim_start_matches('\\')).is_none())
    }

    /// One markup command application: the command word, then exactly as many markup arguments
    /// as [`Parser::markup_arity`] says — `0` for anything this parse has no database entry for,
    /// which is the honest fallback `docs/LILYPOND-GRAMMAR.md` §7 requires rather than a guess.
    fn parse_markup_command_call(&mut self) {
        self.start_node(SyntaxKind::MarkupCommandCall);
        let raw = self.current_text_owned();
        let name = raw.strip_prefix('\\').unwrap_or(&raw).to_owned();
        self.bump(); // the command word
        if SCORE_COMMANDS.contains(&name.as_str()) && self.current() == Some(TokenKind::LBrace) {
            self.skip_trivia();
            self.start_node(SyntaxKind::MarkupScoreBlock);
            self.parse_braced_structural_body(SyntaxKind::MarkupScoreBlock);
            self.finish_node();
            self.finish_node();
            return;
        }
        let arity = self.markup_arity(&name);
        for index in 0..arity {
            self.skip_trivia();
            if self.at_eof() || self.at_markup_recovery_boundary() {
                break;
            }
            // `\if \on-first-page-of-part …`: a procedure given by name is not a markup command.
            if self.current() == Some(TokenKind::CommandWord) && self.takes_procedure(&name, index)
            {
                self.bump();
            } else {
                self.parse_one_markup();
            }
        }
        self.finish_node();
    }

    /// Whether argument `index` of the markup command `name` is a Scheme procedure.
    fn takes_procedure(&self, name: &str, index: usize) -> bool {
        self.builtins()
            .and_then(|db| db.markup_command(name))
            .and_then(|info| info.argument_predicates.get(index))
            .is_some_and(|predicate| predicate == "procedure?")
    }

    /// The arity to consume for a markup command named `name` (without its leading `\`): the real,
    /// extracted value from [`Parser::builtins`]'s [`BuiltinDb::markup_command`] when a database
    /// was given to this parse, or `0` — the honest fallback — when this parse has no database at
    /// all.
    fn markup_arity(&self, name: &str) -> usize {
        self.builtins()
            .and_then(|db| db.markup_command(name))
            .map_or(0, |info| info.arity)
    }
}
