// SPDX-License-Identifier: MIT OR Apache-2.0

//! What one embedded Scheme region says about names: which it defines, and which it reads.
//!
//! **Owns**: [`read`] and [`Names`].
//!
//! **Does not own**: what any of the Scheme means. The syntax tree keeps a region as one flat
//! [`SyntaxKind::SchemeExpr`] and nothing here evaluates it (ADR-0002); only its list shape is
//! read — enough to recognise a `define`, a form that binds local names, and a quotation.
//!
//! Every question is answered with token indices and loops, never recursion, so that nesting depth
//! costs no call stack, for the reason `crate::lexer::scheme` gives for its own helpers.
//!
//! # Locals are taken for the whole region
//!
//! A name bound anywhere in the region — a parameter, a `let` binding — is not read as a global
//! anywhere in that region. This can leave a real global use unanswered; the opposite error, a
//! local answered by an unrelated global of the same name, is the one worth ruling out.

use rustc_hash::FxHashSet;

use crate::syntax::{SyntaxKind, SyntaxNode, SyntaxToken};

/// The names of one region.
#[derive(Debug, Default)]
pub(super) struct Names {
    /// The name token of every definition that is not local to some other form.
    pub(super) definitions: Vec<SyntaxToken>,
    /// Every symbol read that no form of the region binds, with whether a `#` or `$` escape names
    /// it directly (`#name`) rather than it standing inside an expression.
    pub(super) reads: Vec<(SyntaxToken, bool)>,
}

/// The names `region`, a [`SyntaxKind::SchemeExpr`], defines and reads.
pub(super) fn read(region: &SyntaxNode) -> Names {
    let tokens: Vec<SyntaxToken> = region
        .children_with_tokens()
        .filter_map(|element| element.as_token().cloned())
        .filter(|token| !is_trivia(token.kind()))
        .collect();
    let shape = Shape::of(&tokens);
    let quoted = shape.quoted();
    let forms = shape.forms(&quoted);

    let mut names = Names {
        definitions: forms
            .definitions
            .iter()
            .filter_map(|&index| tokens.get(index).cloned())
            .collect(),
        reads: Vec::new(),
    };
    for (index, token) in tokens.iter().enumerate() {
        if token.kind() != SyntaxKind::SchemeAtom
            || quoted.get(index) == Some(&true)
            || forms.naming.contains(&index)
            || forms.bound.contains(token.text())
        {
            continue;
        }
        let direct = index
            .checked_sub(1)
            .and_then(|before| tokens.get(before))
            .is_some_and(|before| before.kind() == SyntaxKind::SchemeOpenAtom);
        names.reads.push((token.clone(), direct));
    }
    names
}

const fn is_trivia(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::Whitespace
            | SyntaxKind::LineComment
            | SyntaxKind::BlockComment
            | SyntaxKind::UnterminatedBlockComment
            | SyntaxKind::SchemeLineComment
            | SyntaxKind::SchemeBlockComment
            | SyntaxKind::UnterminatedSchemeBlockComment
            | SyntaxKind::SchemeDatumComment
            | SyntaxKind::Bom
    )
}

const fn is_prefix(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SchemeOpenAtom
            | SyntaxKind::SchemeQuote
            | SyntaxKind::SchemeQuasiquote
            | SyntaxKind::SchemeUnquote
            | SyntaxKind::SchemeUnquoteSplicing
    )
}

const fn is_list_open(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::SchemeOpenList | SyntaxKind::SchemeLParen | SyntaxKind::SchemeVectorOpen
    )
}

/// What the binding forms of a region say, as token indices.
#[derive(Default)]
struct Forms<'a> {
    definitions: Vec<usize>,
    /// Tokens that introduce a name, and so do not read one.
    naming: FxHashSet<usize>,
    bound: FxHashSet<&'a str>,
}

/// The list structure of a region's significant tokens.
struct Shape<'a> {
    tokens: &'a [SyntaxToken],
    /// For an opening token, the index of the token that closes it; the token count if nothing
    /// does.
    close: Vec<usize>,
    /// The index just past the datum that starts at each token.
    next: Vec<usize>,
}

impl<'a> Shape<'a> {
    fn of(tokens: &'a [SyntaxToken]) -> Self {
        let count = tokens.len();
        let mut close = vec![count; count];
        let mut open: Vec<usize> = Vec::new();
        let kind_of = |index: usize| tokens.get(index).map(SyntaxToken::kind);
        for (index, token) in tokens.iter().enumerate() {
            match token.kind() {
                SyntaxKind::SchemeSandwichOpen => open.push(index),
                kind if is_list_open(kind) => open.push(index),
                SyntaxKind::SchemeRParen => {
                    if open
                        .last()
                        .is_some_and(|&last| kind_of(last).is_some_and(is_list_open))
                    {
                        if let Some(slot) = open.pop().and_then(|last| close.get_mut(last)) {
                            *slot = index;
                        }
                    }
                }
                SyntaxKind::SchemeSandwichClose => {
                    while let Some(last) = open.pop() {
                        if let Some(slot) = close.get_mut(last) {
                            *slot = index;
                        }
                        if kind_of(last) == Some(SyntaxKind::SchemeSandwichOpen) {
                            break;
                        }
                    }
                }
                _ => {}
            }
        }

        // Backwards, so that a chain of prefixes is followed once rather than once per prefix.
        let mut next = vec![count; count];
        for (index, token) in tokens.iter().enumerate().rev() {
            let kind = token.kind();
            let end = if is_prefix(kind) {
                next.get(index + 1).copied().unwrap_or(count)
            } else if is_list_open(kind) || kind == SyntaxKind::SchemeSandwichOpen {
                close.get(index).map_or(count, |&end| (end + 1).min(count))
            } else {
                index + 1
            };
            if let Some(slot) = next.get_mut(index) {
                *slot = end;
            }
        }

        Self {
            tokens,
            close,
            next,
        }
    }

    /// Whether each token is quoted data.
    fn quoted(&self) -> Vec<bool> {
        let mut quotations: Vec<(usize, bool)> = Vec::new();
        let mut quoted = Vec::with_capacity(self.tokens.len());
        for (index, token) in self.tokens.iter().enumerate() {
            while quotations.last().is_some_and(|&(end, _)| end <= index) {
                quotations.pop();
            }
            quoted.push(quotations.last().is_some_and(|&(_, is_quoted)| is_quoted));
            let end = self.next.get(index).copied().unwrap_or(self.tokens.len());
            match token.kind() {
                SyntaxKind::SchemeQuote | SyntaxKind::SchemeQuasiquote => {
                    quotations.push((end, true));
                }
                SyntaxKind::SchemeUnquote | SyntaxKind::SchemeUnquoteSplicing => {
                    quotations.push((end, false));
                }
                _ => {}
            }
        }
        quoted
    }

    /// Where each datum directly inside the list opened at `open` starts.
    fn items(&self, open: usize) -> impl Iterator<Item = usize> + '_ {
        let end = self.close.get(open).copied().unwrap_or(0);
        std::iter::successors(Some(open + 1), |&item| self.next.get(item).copied())
            .take_while(move |&item| item < end)
    }

    fn is_list(&self, index: usize) -> bool {
        self.tokens
            .get(index)
            .is_some_and(|token| is_list_open(token.kind()))
    }

    fn symbol(&self, index: usize) -> Option<&'a str> {
        self.tokens
            .get(index)
            .filter(|token| token.kind() == SyntaxKind::SchemeAtom)
            .map(SyntaxToken::text)
    }

    /// Record the name a parameter or binding introduces: the symbol itself, or the first symbol
    /// of a `(name default)` pair.
    fn bind(&self, index: usize, forms: &mut Forms<'a>) {
        let index = if self.is_list(index) {
            index + 1
        } else {
            index
        };
        if let Some(name) = self.symbol(index) {
            forms.naming.insert(index);
            forms.bound.insert(name);
        }
    }

    /// Bind every name of a parameter list, or the one symbol that stands for all of them.
    fn bind_parameters(&self, index: usize, forms: &mut Forms<'a>) {
        if self.is_list(index) {
            for parameter in self.items(index) {
                self.bind(parameter, forms);
            }
        } else {
            self.bind(index, forms);
        }
    }

    /// Record `(name parameters…)`, the head of a definition that takes arguments.
    fn signature(&self, index: usize, global: bool, forms: &mut Forms<'a>) {
        let mut items = self.items(index);
        let Some(name) = items.next() else {
            return;
        };
        if self.symbol(name).is_some() {
            forms.naming.insert(name);
            if global {
                forms.definitions.push(name);
            }
        }
        for parameter in items {
            self.bind(parameter, forms);
        }
    }

    fn forms(&self, quoted: &[bool]) -> Forms<'a> {
        let mut forms = Forms::default();
        // Where each enclosing form that makes definitions local ends.
        let mut scopes: Vec<usize> = Vec::new();
        for open in 0..self.tokens.len() {
            if !self.is_list(open) || quoted.get(open) == Some(&true) {
                continue;
            }
            while scopes.last().is_some_and(|&end| end < open) {
                scopes.pop();
            }
            let global = scopes.is_empty();
            let mut items = self.items(open);
            let Some(head) = items.next().and_then(|head| self.symbol(head)) else {
                continue;
            };
            let Some(first) = items.next() else {
                continue;
            };
            match head {
                "define" | "define*" | "define-public" | "define*-public"
                | "define-safe-public" | "define-macro" | "define-once" => {
                    if self.is_list(first) {
                        self.signature(first, global, &mut forms);
                    } else if self.symbol(first).is_some() {
                        forms.naming.insert(first);
                        if global {
                            forms.definitions.push(first);
                        }
                    }
                }
                "define-markup-command" | "define-markup-list-command" => {
                    if self.is_list(first) {
                        self.signature(first, global, &mut forms);
                    }
                    let mut properties_next = false;
                    for item in items {
                        if properties_next {
                            self.bind_parameters(item, &mut forms);
                        }
                        properties_next = self
                            .tokens
                            .get(item)
                            .is_some_and(|token| token.text().ends_with("properties"));
                    }
                }
                "define-music-function"
                | "define-event-function"
                | "define-scheme-function"
                | "define-void-function"
                | "lambda"
                | "lambda*" => self.bind_parameters(first, &mut forms),
                "let" | "let*" | "letrec" | "letrec*" | "do" => {
                    if self.is_list(first) {
                        self.bind_parameters(first, &mut forms);
                    } else {
                        // A named `let`: the loop's own name, then its bindings.
                        self.bind(first, &mut forms);
                        if let Some(bindings) = items.next() {
                            self.bind_parameters(bindings, &mut forms);
                        }
                    }
                }
                _ => continue,
            }
            scopes.push(self.close.get(open).copied().unwrap_or(self.tokens.len()));
        }
        forms
    }
}
