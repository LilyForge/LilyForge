// SPDX-License-Identifier: MIT OR Apache-2.0

//! Semantic tokens, full and delta.
//!
//! # The legend
//!
//! Standard LSP vocabulary where it fits (`comment`, `string`, `function` for commands, `number`
//! for duration digits, `variable` for a plain identifier), plus custom types most clients still
//! render usefully without recognising by name: `pitch` for a note name, and — inside Scheme —
//! `punctuation` for a list's parentheses and `constant` for a boolean or character literal.
//!
//! Scheme is classified by role rather than painted as one block: its comments and strings share
//! LilyPond's types, a special form (`define`, `lambda`, `let`, …) is a `keyword`, a numeric atom a
//! `number`, any other atom a `variable`, and a quote mark or the `#`/`$` that enters Scheme an
//! `operator`. Which atoms are special forms is a fixed list read off the atom's spelling —
//! presentation only, as ADR-0004 allows: nothing here evaluates Scheme or decides what a binding
//! means, and a user's own macro is a `variable` like any other symbol.
//!
//! Two modifiers. `unresolved` applies to a `pitch` token whose spelling does not resolve against
//! the active pitch-name language — the same fact `LP0004` reports as a diagnostic, visible here as
//! a highlight. `embeddedScheme` marks every token read in Scheme mode, the injected-language
//! region, so a client can still style that region as a whole.
//!
//! A token spanning several lines (a block comment, a string with a newline in it) is sent as one
//! token per line: LSP semantic tokens cannot cross a line boundary.
//!
//! # Delta encoding
//!
//! [`diff_tokens`] computes only a common **prefix**: the longest run of tokens, from the start of
//! the file, that are byte-for-byte identical between the previous and current computation. Every
//! LSP semantic token is delta-encoded relative to the one before it, so a change anywhere except
//! that prefix invalidates every token after the last unchanged one — a suffix-matching
//! optimisation is possible but has to special-case the seam token's now-different relative
//! position, and a prefix-only diff sidesteps that correctness hazard entirely at the cost of not
//! minimising the edit maximally for a change near the start of a large file. It is still a real
//! saving for the common case (a small edit anywhere but the very start), which is what this
//! crate's own benchmark measures.

use std::sync::Mutex;

use lilycore::id::FileId;
use lilycore::span::TextRange;
use lilycore::text::{PositionEncoding, Text};
use lilyparse::builtins::BuiltinDb;
use lilyparse::music::{resolve_pitch, LanguageTimeline, DEFAULT_LANGUAGE};
use lilyparse::syntax::{SyntaxElement, SyntaxKind, SyntaxNode, SyntaxToken};
use lsp_types::{
    SemanticToken, SemanticTokenModifier, SemanticTokenType, SemanticTokens, SemanticTokensDelta,
    SemanticTokensEdit, SemanticTokensFullDeltaResult, SemanticTokensLegend, SemanticTokensResult,
};

use crate::negotiate;
use crate::server::LanguageServer;

/// One document's most recently computed full token list, cached so the next
/// `semanticTokens/full/delta` request can diff against it. Held behind a [`Mutex`], not a
/// `RefCell`, because [`LanguageServer::semantic_tokens_full`] and
/// [`LanguageServer::semantic_tokens_delta`] both take `&self` — every per-document query in this
/// crate does — so updating this cache as a side effect of an otherwise-read-only call needs
/// interior mutability, and `apps/lilyls-server`'s bounded worker pool calls query methods from
/// more than one thread at once: a `RefCell` would make `LanguageServer` `!Sync` and rule that out
/// entirely, where a `RefCell`-only crate could get away with one. Nothing here is held across an
/// `.await` (this crate has none), so the lock is always released before the method returns — a
/// plain `Mutex`, not `RwLock`, is the right tool since every access here is a short, exclusive
/// read-modify-write, never a long-lived shared read.
#[derive(Debug, Clone)]
pub(crate) struct CachedTokens {
    result_id: String,
    tokens: Vec<SemanticToken>,
}

pub(crate) type TokenCache = Mutex<rustc_hash::FxHashMap<FileId, CachedTokens>>;

const COMMENT: u32 = 0;
const STRING: u32 = 1;
const FUNCTION: u32 = 2;
const NUMBER: u32 = 3;
const VARIABLE: u32 = 4;
const PITCH: u32 = 5;
const KEYWORD: u32 = 6;
const OPERATOR: u32 = 7;
const PUNCTUATION: u32 = 8;
const CONSTANT: u32 = 9;
const UNRESOLVED: u32 = 1;
const EMBEDDED_SCHEME: u32 = 1 << 1;

pub(crate) fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: vec![
            SemanticTokenType::COMMENT,
            SemanticTokenType::STRING,
            SemanticTokenType::FUNCTION,
            SemanticTokenType::NUMBER,
            SemanticTokenType::VARIABLE,
            SemanticTokenType::new("pitch"),
            SemanticTokenType::KEYWORD,
            SemanticTokenType::OPERATOR,
            SemanticTokenType::new("punctuation"),
            SemanticTokenType::new("constant"),
        ],
        token_modifiers: vec![
            SemanticTokenModifier::new("unresolved"),
            SemanticTokenModifier::new("embeddedScheme"),
        ],
    }
}

/// The Scheme special forms and definition macros coloured as keywords: Guile's core syntax, plus
/// the `define-…-function`/`define-markup-…` forms LilyPond adds and a score's Scheme is mostly
/// written in. A spelling, not a binding — see this module's own doc.
const SCHEME_KEYWORDS: &[&str] = &[
    "and",
    "begin",
    "case",
    "case-lambda",
    "cond",
    "define",
    "define*",
    "define-event-function",
    "define-macro",
    "define-markup-command",
    "define-markup-list-command",
    "define-module",
    "define-music-function",
    "define-public",
    "define-record-type",
    "define-scheme-function",
    "define-syntax",
    "define-void-function",
    "delay",
    "do",
    "else",
    "if",
    "lambda",
    "lambda*",
    "let",
    "let*",
    "let-values",
    "letrec",
    "letrec*",
    "or",
    "quasiquote",
    "quote",
    "set!",
    "syntax-rules",
    "unless",
    "unquote",
    "unquote-splicing",
    "use-modules",
    "when",
];

/// Whether a Scheme atom reads as a number: an optional sign, then digits with at most the
/// decimal point, rational slash and exponent Guile's reader accepts in a plain decimal literal
/// (`3`, `-0.5`, `.5`, `1/4`, `1e-3`), or a signed infinity or NaN. Deliberately rejects `1+` and
/// `1-`, which are Guile procedures, not numbers.
fn is_scheme_number(atom: &str) -> bool {
    let unsigned = atom.strip_prefix(['+', '-']).unwrap_or(atom);
    if unsigned.len() < atom.len() && matches!(unsigned, "inf.0" | "nan.0") {
        return true;
    }
    let bytes = unsigned.as_bytes();
    let starts_numeric = match bytes {
        [first, ..] if first.is_ascii_digit() => true,
        [b'.', second, ..] => second.is_ascii_digit(),
        _ => false,
    };
    let mut previous = None;
    starts_numeric
        && bytes.iter().all(|&byte| {
            let allowed = match byte {
                b'0'..=b'9' | b'.' | b'/' | b'e' | b'E' => true,
                b'+' | b'-' => matches!(previous, Some(b'e' | b'E')),
                _ => false,
            };
            previous = Some(byte);
            allowed
        })
}

fn classify_scheme_atom(atom: &str) -> u32 {
    if SCHEME_KEYWORDS.contains(&atom) {
        KEYWORD
    } else if is_scheme_number(atom) {
        NUMBER
    } else if atom == "#" {
        // A reader-macro prefix the lexer does not name (`#'`, `#:`, …): part of the notation,
        // not a symbol.
        OPERATOR
    } else {
        VARIABLE
    }
}

impl LanguageServer {
    /// `None` for a document that is not open or an already-cancelled `token`.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn semantic_tokens_full(
        &self,
        params: lsp_types::SemanticTokensParams,
        token: &lilycore::cancel::CancellationToken,
    ) -> Option<SemanticTokensResult> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let data = self.compute_semantic_tokens(file, encoding, token)?;
        let result_id = self.result_id_for(file);
        self.semantic_tokens_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                file,
                CachedTokens {
                    result_id: result_id.clone(),
                    tokens: data.clone(),
                },
            );
        Some(SemanticTokensResult::Tokens(SemanticTokens {
            result_id: Some(result_id),
            data,
        }))
    }

    /// As [`semantic_tokens_full`](Self::semantic_tokens_full), but returns an edit against
    /// `params.previous_result_id` when that id matches what this server last computed for the file
    /// — falling back to a full recomputation (never a wrong or inconsistent edit) whenever it does
    /// not, exactly as the stale-version rule of document synchronisation discards rather than
    /// misapplies a response computed against state that has moved on.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn semantic_tokens_delta(
        &self,
        params: lsp_types::SemanticTokensDeltaParams,
        token: &lilycore::cancel::CancellationToken,
    ) -> Option<SemanticTokensFullDeltaResult> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let new_data = self.compute_semantic_tokens(file, encoding, token)?;
        let new_result_id = self.result_id_for(file);
        let previous = self
            .semantic_tokens_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&file)
            .cloned();
        self.semantic_tokens_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(
                file,
                CachedTokens {
                    result_id: new_result_id.clone(),
                    tokens: new_data.clone(),
                },
            );

        if let Some(previous) = previous {
            if previous.result_id == params.previous_result_id {
                let edits = diff_tokens(&previous.tokens, &new_data);
                return Some(SemanticTokensFullDeltaResult::TokensDelta(
                    SemanticTokensDelta {
                        result_id: Some(new_result_id),
                        edits,
                    },
                ));
            }
        }
        Some(SemanticTokensFullDeltaResult::Tokens(SemanticTokens {
            result_id: Some(new_result_id),
            data: new_data,
        }))
    }

    fn result_id_for(&self, file: FileId) -> String {
        format!("{:?}-{}", file, self.workspace.vfs().version(file))
    }

    fn compute_semantic_tokens(
        &self,
        file: FileId,
        encoding: PositionEncoding,
        token: &lilycore::cancel::CancellationToken,
    ) -> Option<Vec<SemanticToken>> {
        let text = self.workspace.vfs().contents(file).ok()?;
        let snapshot = self.host.snapshot();
        let parse = snapshot.parse(file, token)?;
        let root = parse.syntax();
        let db = crate::server::builtin_db();
        let timeline = LanguageTimeline::new(&root);

        let mut raw = Vec::new();
        collect_tokens(&root, &mut raw);

        let mut prev_line = 0u32;
        let mut prev_start = 0u32;
        let mut out = Vec::with_capacity(raw.len());
        for syntax_token in raw {
            token.check().ok()?;
            let Some((token_type, modifiers)) = classify(&syntax_token, &timeline, db) else {
                continue;
            };
            for range in line_pieces(&text, syntax_token.text_range(), encoding) {
                let delta_line = range.start.line - prev_line;
                let delta_start = if delta_line == 0 {
                    range.start.character - prev_start
                } else {
                    range.start.character
                };
                out.push(SemanticToken {
                    delta_line,
                    delta_start,
                    length: range.end.character - range.start.character,
                    token_type,
                    token_modifiers_bitset: modifiers,
                });
                prev_line = range.start.line;
                prev_start = range.start.character;
            }
        }
        Some(out)
    }
}

/// `range` as LSP ranges that each stay on one line: the range itself when it already does,
/// otherwise its part of every line it touches, each line's terminator excluded and an empty part
/// (a blank line inside a block comment) dropped.
fn line_pieces(text: &Text, range: TextRange, encoding: PositionEncoding) -> Vec<lsp_types::Range> {
    let Some(whole) = negotiate::text_range_to_lsp_range(text, range, encoding) else {
        return Vec::new();
    };
    if whole.start.line == whole.end.line {
        return vec![whole];
    }
    let index = text.line_index();
    (whole.start.line..=whole.end.line)
        .filter_map(|line| {
            let line_range = index.line_range(line)?;
            let start = line_range.start().max(range.start());
            let end = line_range.end().min(range.end());
            if start >= end {
                return None;
            }
            let piece = TextRange::new(start, end).ok()?;
            negotiate::text_range_to_lsp_range(text, piece, encoding)
        })
        .collect()
}

fn collect_tokens(node: &SyntaxNode, out: &mut Vec<SyntaxToken>) {
    for element in node.children_with_tokens() {
        match element {
            SyntaxElement::Token(token) => out.push(token),
            SyntaxElement::Node(child) => collect_tokens(&child, out),
        }
    }
}

fn classify(
    syntax_token: &SyntaxToken,
    timeline: &LanguageTimeline,
    db: &BuiltinDb,
) -> Option<(u32, u32)> {
    match syntax_token.kind() {
        SyntaxKind::LineComment
        | SyntaxKind::BlockComment
        | SyntaxKind::UnterminatedBlockComment => Some((COMMENT, 0)),
        SyntaxKind::SchemeLineComment
        | SyntaxKind::SchemeBlockComment
        | SyntaxKind::UnterminatedSchemeBlockComment
        | SyntaxKind::SchemeDatumComment => Some((COMMENT, EMBEDDED_SCHEME)),

        SyntaxKind::String | SyntaxKind::UnterminatedString => Some((STRING, 0)),
        SyntaxKind::SchemeString | SyntaxKind::UnterminatedSchemeString => {
            Some((STRING, EMBEDDED_SCHEME))
        }

        SyntaxKind::CommandWord => Some((FUNCTION, 0)),

        SyntaxKind::Unsigned => Some((NUMBER, 0)),

        // `#(`, `$(`, `#{`, `#}`: each opens or closes a bracketed region, and reads with the
        // parentheses it pairs with rather than with the `#`/`$` that enters a bare atom.
        SyntaxKind::SchemeOpenList
        | SyntaxKind::SchemeSandwichOpen
        | SyntaxKind::SchemeSandwichClose
        | SyntaxKind::SchemeLParen
        | SyntaxKind::SchemeRParen
        | SyntaxKind::SchemeVectorOpen => Some((PUNCTUATION, EMBEDDED_SCHEME)),

        SyntaxKind::SchemeOpenAtom
        | SyntaxKind::SchemeQuote
        | SyntaxKind::SchemeQuasiquote
        | SyntaxKind::SchemeUnquote
        | SyntaxKind::SchemeUnquoteSplicing => Some((OPERATOR, EMBEDDED_SCHEME)),

        SyntaxKind::SchemeBool | SyntaxKind::SchemeChar => Some((CONSTANT, EMBEDDED_SCHEME)),

        SyntaxKind::SchemeAtom => {
            Some((classify_scheme_atom(syntax_token.text()), EMBEDDED_SCHEME))
        }

        SyntaxKind::Word => {
            let parent_kind = syntax_token.parent().map(|parent| parent.kind());
            if matches!(
                parent_kind,
                Some(SyntaxKind::NoteEvent | SyntaxKind::ChordPitch | SyntaxKind::ChordModeNote)
            ) {
                let language = timeline.active_at(syntax_token.text_range().start());
                let table = db
                    .pitch_names(language)
                    .or_else(|| db.pitch_names(DEFAULT_LANGUAGE));
                let resolved = table
                    .and_then(|table| resolve_pitch(syntax_token.text(), table))
                    .is_some();
                Some((PITCH, if resolved { 0 } else { UNRESOLVED }))
            } else {
                Some((VARIABLE, 0))
            }
        }

        _ => None,
    }
}

fn tokens_eq(a: &SemanticToken, b: &SemanticToken) -> bool {
    a.delta_line == b.delta_line
        && a.delta_start == b.delta_start
        && a.length == b.length
        && a.token_type == b.token_type
        && a.token_modifiers_bitset == b.token_modifiers_bitset
}

fn diff_tokens(old: &[SemanticToken], new: &[SemanticToken]) -> Vec<SemanticTokensEdit> {
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && tokens_eq(&old[prefix], &new[prefix]) {
        prefix += 1;
    }
    if prefix == old.len() && prefix == new.len() {
        return Vec::new();
    }
    let data = new[prefix..].to_vec();
    let edit = SemanticTokensEdit {
        #[allow(clippy::cast_possible_truncation)]
        start: (prefix * 5) as u32,
        #[allow(clippy::cast_possible_truncation)]
        delete_count: ((old.len() - prefix) * 5) as u32,
        data: Some(data),
    };
    vec![edit]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheme_numbers_are_told_from_symbols() {
        for number in [
            "3", "-3", "+3", "0.5", ".5", "-0.5", "1/4", "1e10", "1e-3", "+inf.0", "-nan.0",
        ] {
            assert!(is_scheme_number(number), "{number} should read as a number");
        }
        for symbol in [
            "1+",
            "1-",
            "-",
            "+",
            ".",
            "...",
            "e",
            "x1",
            "inf.0",
            "ly:make-moment",
            "",
        ] {
            assert!(
                !is_scheme_number(symbol),
                "{symbol} should not read as a number"
            );
        }
    }

    #[test]
    fn scheme_atoms_are_classified_by_spelling() {
        assert_eq!(classify_scheme_atom("define-music-function"), KEYWORD);
        assert_eq!(classify_scheme_atom("lambda"), KEYWORD);
        assert_eq!(classify_scheme_atom("42"), NUMBER);
        assert_eq!(classify_scheme_atom("#"), OPERATOR);
        assert_eq!(classify_scheme_atom("ly:grob-property"), VARIABLE);
        assert_eq!(classify_scheme_atom("my-define"), VARIABLE);
    }

    #[test]
    fn the_legend_names_every_type_and_modifier_this_module_emits() {
        let legend = legend();
        for token_type in [
            COMMENT,
            STRING,
            FUNCTION,
            NUMBER,
            VARIABLE,
            PITCH,
            KEYWORD,
            OPERATOR,
            PUNCTUATION,
            CONSTANT,
        ] {
            assert!((token_type as usize) < legend.token_types.len());
        }
        assert_eq!(legend.token_modifiers.len(), 2);
        assert_eq!(UNRESOLVED | EMBEDDED_SCHEME, 0b11);
    }
}
