// SPDX-License-Identifier: MIT OR Apache-2.0

//! The cross-file definitions/references index.
//!
//! **Owns**: [`Index`], [`Definition`], [`DefinitionKind`], [`Reference`] and [`Index::build`].
//!
//! # What counts as a definition
//!
//! Every `identifier = value` [`crate::ast::Assignment`] ([`DefinitionKind::Assignment`]); every
//! name an embedded Scheme region defines for the whole program — `#(define name …)`,
//! `#(define-markup-command (name …) …)` and their relatives ([`DefinitionKind::SchemeBinding`],
//! listed apart by [`Index::scheme_definitions`]); and every `\new`/`\context Context = "name"` context alias
//! ([`DefinitionKind::ContextAlias`], `crate::ast::NewContext::name`). A context alias's name is a
//! *string*, never a backslash-prefixed identifier — `\context Staff = "up"` is continued by
//! writing the same quoted string again, not by a `\up`-shaped reference — so, unlike an
//! assignment, a context alias is recorded only as a [`Definition`]. This module does not attempt
//! to build a [`Reference`] for it: doing so would require guessing which of several
//! `NewContextExpr` nodes sharing one name is the "real" definition and which are continuations,
//! a distinction this crate's syntax tree does not make and [`docs/GLOSSARY.md`] does not ask this
//! layer to resolve. The same rule runs the other way in `resolve`: an alias never *answers* a
//! `\foo` reference either, however exactly its name matches — only a
//! [`DefinitionKind::Assignment`] does.
//!
//! # What counts as a reference, and the ambiguity this module resolves
//!
//! `crate::semantic::symbols`'s own documentation already states the seam this module lives on:
//! "a bare `\foo` surfaces as a zero-argument [`crate::ast::MusicFunctionCall`] or a bare command
//! word, indistinguishable at the syntax layer from an unknown command." A
//! [`crate::ast::MusicFunctionCall`] is therefore genuinely ambiguous between "call a music
//! function" and "reference a previously assigned identifier" — **except** that referencing an
//! identifier never takes arguments (LilyPond has no syntax for passing arguments to a plain
//! variable reference), while a music function taking one or more arguments unambiguously is a
//! function call, never a reference. This module uses exactly that test:
//!
//! - [`crate::ast::MusicFunctionCall::argument_span`] is `None` (zero arguments) → a candidate
//!   [`Reference`], resolved against this index's own [`Definition`]s only.
//! - A bare command-word assignment value (`alias = \name`) is also a reference.
//! - Any other command word — a call with arguments, a post-event (`_\name`), a word inside
//!   `#{ … #}` or inside markup — is a reference only when the unit defines that name. It is never
//!   recorded as unresolved: `crate::diagnostics::convert`'s "unknown music function" conversion is
//!   what judges a nonzero-argument call against
//!   [`crate::builtins::BuiltinDb::music_function`]. A command word in markup names a markup
//!   command first, so there it can only be answered by a Scheme definition or by an assignment
//!   whose value can be markup — a music variable called `bold` does not claim `\bold`.
//! - A Scheme symbol, `#name` or `(name …)`, is likewise a reference only when the unit defines
//!   that name, and never when it is quoted or bound locally in its own region.
//!
//! A zero-argument call to a real, argument-free builtin (`\pageBreak`) is still indexed as an
//! *unresolved* reference here, because this module deliberately carries no
//! [`crate::builtins::BuiltinDb`] dependency — resolving a reference against builtin names, as
//! opposed to the compilation unit's own definitions, is `crate::diagnostics::convert`'s job, which
//! checks [`crate::builtins::BuiltinDb::music_function`] before ever emitting an "unresolved
//! reference" diagnostic for one of this index's unresolved [`Reference`]s. Keeping that check out
//! of this module is what lets [`Index::build`] stay a pure function of syntax alone, matching
//! every other query in [`crate::db`].
//!
//! # Resolution across files, deliberately permissive
//!
//! [`Index::build`] does not model `\include`'s real splice-order semantics — doing so would
//! require inlining every included file's text into one virtual document, which this crate never
//! builds (`crate::directives`'s own documentation states the same boundary for exactly this
//! reason). Instead: a reference first looks for the most recent same-file definition at or
//! before its own position (matching [`crate::semantic::symbols::SymbolTable::resolve_active_at`]'s
//! own rule); failing that, it resolves to the first definition of that name in any *other* file of
//! the compilation unit, in the unit's own order, irrespective of position. A Scheme symbol that
//! neither finds may name a definition further down its own file, as a procedure body does. Block-local fields
//! are visible only inside their own header, paper, layout, MIDI, context or with block.
//! Cross-file resolution is a deliberate over-approximation: a handful of genuinely order-dependent uses that real LilyPond would reject
//! resolve here as if they were fine (a false negative), in exchange for never flagging an
//! ordinary cross-file reference as unresolved merely because this module cannot see the true,
//! merged program order (which would otherwise be a much more common false positive).
//!
//! [`docs/GLOSSARY.md`]: https://github.com/LilyForge/LilyForge/blob/main/docs/GLOSSARY.md

mod embedded;

use rustc_hash::{FxHashMap, FxHashSet};

use lilycore::id::FileId;
use lilycore::span::{Span, TextRange, TextSize};

use crate::ast::{Assignment, AstNode, AstToken, MusicFunctionCall, NewContext};
use crate::syntax::{SyntaxKind, SyntaxNode};

/// What a [`Definition`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DefinitionKind {
    /// `identifier = value`.
    Assignment,
    /// `\new`/`\context Context = "name"`.
    ContextAlias,
    /// A name embedded Scheme defines: `#(define name …)` and its relatives.
    SchemeBinding,
}

/// One place an identifier or a context alias is defined.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// The identifier, or the context alias's string name.
    pub name: String,
    /// Where it is defined.
    pub span: Span,
    /// Which kind of definition this is.
    pub kind: DefinitionKind,
}

/// How a [`Reference`] spells the identifier it uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReferenceKind {
    /// `\name`.
    Command,
    /// `#name` or `$name`: the Scheme escape names the identifier itself.
    SchemeVariable,
    /// A symbol inside a Scheme expression: `(name …)`.
    SchemeSymbol,
}

/// One use of an identifier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    /// The identifier used.
    pub name: String,
    /// Where it is used.
    pub span: Span,
    /// Its definition in the compilation unit, if this index found one. `None` is data, not a
    /// defect: an unresolved reference is exactly what `crate::diagnostics::convert`'s conversion
    /// needs, after it has also ruled out a builtin music function of the same name.
    pub resolved: Option<Span>,
    /// How it is spelled.
    pub kind: ReferenceKind,
}

/// The cross-file definitions/references index for one compilation unit.
///
/// Built once, over every file in the unit at once, by [`Index::build`] — see
/// [`crate::db::Snapshot::index`] for the incremental, per-snapshot-memoised entry point most
/// callers want; this type itself is a plain, immutable value with no knowledge of the query
/// engine.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Index {
    definitions: Vec<Definition>,
    scheme_definitions: Vec<Definition>,
    references: Vec<Reference>,
    context_types: FxHashSet<String>,
}

impl Index {
    /// Build the index for a compilation unit given as `(file, root)` pairs, in the unit's own
    /// order (entry first) — exactly [`crate::db::Snapshot::compilation_unit_closure`]'s output,
    /// each paired with that file's parsed root.
    #[must_use]
    pub fn build(files: &[(FileId, SyntaxNode)]) -> Self {
        let order: Vec<FileId> = files.iter().map(|(id, _)| *id).collect();

        let mut definitions = Vec::new();
        let mut scopes = FxHashMap::default();
        let mut by_file: FxHashMap<FileId, Vec<usize>> = FxHashMap::default();
        let mut markup_values = FxHashSet::default();
        let mut context_types = FxHashSet::default();
        for (file, root) in files {
            collect_context_types(root, &mut context_types);
            let start = definitions.len();
            collect_definitions(*file, root, &mut definitions, &mut scopes);
            collect_markup_values(*file, root, &mut markup_values);
            by_file.insert(*file, (start..definitions.len()).collect());
        }

        let mut regions = Vec::new();
        for (file, root) in files {
            for node in root.descendants() {
                if node.kind() != SyntaxKind::SchemeExpr {
                    continue;
                }
                let names = embedded::read(&node);
                for name in &names.definitions {
                    let index = definitions.len();
                    let span = Span::new(*file, name.text_range());
                    markup_values.insert(span);
                    definitions.push(Definition {
                        name: name.text().to_owned(),
                        span,
                        kind: DefinitionKind::SchemeBinding,
                    });
                    by_file.entry(*file).or_default().push(index);
                }
                regions.push((*file, names));
            }
        }

        let lookup = Lookup {
            names: definitions
                .iter()
                .map(|definition| definition.name.as_str())
                .collect(),
            order: &order,
            definitions: &definitions,
            by_file: &by_file,
            scopes: &scopes,
        };
        let mut references = Vec::new();
        for (file, root) in files {
            collect_references(*file, root, &mut references);
        }
        for reference in &mut references {
            reference.resolved = lookup.resolve(&reference.name, reference.span);
        }
        for (file, root) in files {
            collect_defined_commands(*file, root, &lookup, &markup_values, &mut references);
        }
        for (file, names) in &regions {
            for (token, direct) in &names.reads {
                let span = Span::new(*file, token.text_range());
                let resolved = lookup
                    .resolve(token.text(), span)
                    .or_else(|| lookup.later_in_file(token.text(), *file));
                if resolved.is_some() {
                    references.push(Reference {
                        name: token.text().to_owned(),
                        span,
                        resolved,
                        kind: if *direct {
                            ReferenceKind::SchemeVariable
                        } else {
                            ReferenceKind::SchemeSymbol
                        },
                    });
                }
            }
        }

        let (mut scheme_definitions, mut definitions): (Vec<_>, Vec<_>) = definitions
            .into_iter()
            .partition(|definition| definition.kind == DefinitionKind::SchemeBinding);
        let position = |definition: &Definition| {
            (definition.span.file.as_raw(), definition.span.range.start())
        };
        definitions.sort_by_key(position);
        scheme_definitions.sort_by_key(position);
        references
            .sort_by_key(|reference| (reference.span.file.as_raw(), reference.span.range.start()));

        Self {
            definitions,
            scheme_definitions,
            references,
            context_types,
        }
    }

    /// Whether a `\context { … \name Type … }` definition in the unit introduces the context type
    /// `name`.
    #[must_use]
    pub fn defines_context(&self, name: &str) -> bool {
        self.context_types.contains(name)
    }

    /// Every assignment and context alias found, sorted by file then position.
    #[must_use]
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// Every [`DefinitionKind::SchemeBinding`] found, sorted by file then position.
    #[must_use]
    pub fn scheme_definitions(&self) -> &[Definition] {
        &self.scheme_definitions
    }

    /// Every reference found, sorted by file then position.
    #[must_use]
    pub fn references(&self) -> &[Reference] {
        &self.references
    }

    /// Every definition named `name`, in the order [`Index::definitions`] holds them.
    pub fn definitions_named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Definition> {
        self.definitions
            .iter()
            .filter(move |definition| definition.name == name)
    }

    /// Every reference that did not resolve.
    pub fn unresolved_references(&self) -> impl Iterator<Item = &Reference> {
        self.references
            .iter()
            .filter(|reference| reference.resolved.is_none())
    }
}

fn collect_definitions(
    file: FileId,
    root: &SyntaxNode,
    out: &mut Vec<Definition>,
    scopes: &mut FxHashMap<Span, TextRange>,
) {
    for node in root.descendants() {
        if let Some(assignment) = Assignment::cast(node.clone()) {
            if let Some(name) = assignment.name() {
                if let Some(scope) = assignment_scope(assignment.syntax()) {
                    scopes.insert(Span::new(file, name.text_range()), scope);
                }
                out.push(Definition {
                    name: name.text().to_owned(),
                    span: Span::new(file, name.text_range()),
                    kind: DefinitionKind::Assignment,
                });
            }
            continue;
        }
        if let Some(new_context) = NewContext::cast(node) {
            if let Some(name) = new_context.name() {
                out.push(Definition {
                    name: name.value(),
                    span: Span::new(file, name.syntax().text_range()),
                    kind: DefinitionKind::ContextAlias,
                });
            }
        }
    }
}

/// The assignments whose value can stand where markup is expected: markup itself, a string, or
/// Scheme, which may produce either.
fn collect_markup_values(file: FileId, root: &SyntaxNode, out: &mut FxHashSet<Span>) {
    for assignment in root.descendants().filter_map(Assignment::cast) {
        let Some(name) = assignment.name() else {
            continue;
        };
        let markup = assignment.value().is_some_and(|value| {
            matches!(
                value.kind(),
                SyntaxKind::MarkupExpr | SyntaxKind::SchemeExpr | SyntaxKind::String
            )
        });
        if markup {
            out.insert(Span::new(file, name.text_range()));
        }
    }
}

/// The context types the unit's own context definitions name with `\name`.
fn collect_context_types(root: &SyntaxNode, out: &mut FxHashSet<String>) {
    for call in root.descendants().filter_map(MusicFunctionCall::cast) {
        let in_definition = call
            .syntax()
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::ContextDefBlock);
        if !in_definition || call.name().is_none_or(|name| name.text() != "\\name") {
            continue;
        }
        let Some(argument) = call.arguments().next() else {
            continue;
        };
        if let Some(token) = argument.as_token() {
            out.insert(token.text().trim_matches('"').to_owned());
        }
    }
}

/// Block-local fields must not shadow music identifiers outside their own block, nor leak
/// into another file in the compilation unit. Ordinary music braces do not introduce a scope.
fn assignment_scope(node: &SyntaxNode) -> Option<TextRange> {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if matches!(
            ancestor.kind(),
            SyntaxKind::HeaderBlock
                | SyntaxKind::PaperBlock
                | SyntaxKind::LayoutBlock
                | SyntaxKind::MidiBlock
                | SyntaxKind::ContextDefBlock
                | SyntaxKind::WithBlock
        ) {
            return Some(ancestor.text_range());
        }
        current = ancestor.parent();
    }
    None
}

fn collect_references(file: FileId, root: &SyntaxNode, out: &mut Vec<Reference>) {
    for node in root.descendants() {
        let name = if let Some(call) = MusicFunctionCall::cast(node.clone()) {
            // A call with arguments is not an identifier reference.
            if call.argument_span().is_some() {
                continue;
            }
            call.name()
        } else {
            // An alias assignment (`other = \lower`) stores its RHS as a bare token.
            // Inspect the value itself so a dimension's trailing \mm is not a reference.
            Assignment::cast(node)
                .and_then(|assignment| assignment.value())
                .and_then(|value| value.as_token().cloned())
                .filter(|token| token.kind() == SyntaxKind::CommandWord)
        };
        let Some(name) = name else {
            continue;
        };
        // The `CommandWord` token's text includes its leading `\` (`docs/LILYPOND-GRAMMAR.md`
        // §5.4); an assignment's identifier never carries one, so it is stripped here to compare
        // like with like against `Definition::name`.
        out.push(Reference {
            name: name
                .text()
                .strip_prefix('\\')
                .unwrap_or(name.text())
                .to_owned(),
            span: Span::new(file, name.text_range()),
            resolved: None,
            kind: ReferenceKind::Command,
        });
    }
}

/// Record every command word [`collect_references`] left out that names something the unit
/// defines.
fn collect_defined_commands(
    file: FileId,
    root: &SyntaxNode,
    lookup: &Lookup<'_>,
    markup_values: &FxHashSet<Span>,
    out: &mut Vec<Reference>,
) {
    let recorded: FxHashSet<TextSize> = out
        .iter()
        .filter(|reference| reference.span.file == file)
        .map(|reference| reference.span.range.start())
        .collect();
    for node in root.descendants() {
        let in_markup = node.kind() == SyntaxKind::MarkupCommandCall;
        for element in node.children_with_tokens() {
            let Some(token) = element.as_token() else {
                continue;
            };
            if token.kind() != SyntaxKind::CommandWord
                || recorded.contains(&token.text_range().start())
            {
                continue;
            }
            let name = token.text().strip_prefix('\\').unwrap_or(token.text());
            let span = Span::new(file, token.text_range());
            let Some(target) = lookup.resolve(name, span) else {
                continue;
            };
            if in_markup && !markup_values.contains(&target) {
                continue;
            }
            out.push(Reference {
                name: name.to_owned(),
                span,
                resolved: Some(target),
                kind: ReferenceKind::Command,
            });
        }
    }
}

/// The definitions of a compilation unit, arranged for resolution.
struct Lookup<'a> {
    /// Every defined name. Most words a score uses are LilyPond's own, and this answers for them
    /// without searching the unit file by file.
    names: FxHashSet<&'a str>,
    order: &'a [FileId],
    definitions: &'a [Definition],
    by_file: &'a FxHashMap<FileId, Vec<usize>>,
    scopes: &'a FxHashMap<Span, TextRange>,
}

impl Lookup<'_> {
    /// Resolve one reference: the most recent same-file [`DefinitionKind::Assignment`] at or before
    /// its position, or failing that, the first assignment of that name in any other file, in unit
    /// order — see this module's own documentation for why cross-file resolution is deliberately
    /// order-insensitive.
    ///
    /// Only an assignment or a Scheme definition can answer a reference. A [`DefinitionKind::ContextAlias`] shares
    /// the same [`Definition::name`] string but lives in a different namespace entirely (this
    /// module's own documentation: an alias "is continued by writing the same quoted string again,
    /// not by a `\up`-shaped reference"), and a piano score puts both within a line of each other —
    /// `\new Staff = "upper" \upper`, whose `\upper` refers to the `upper = …` an `\include`d file
    /// makes. Letting the alias answer sent every such reference to the quoted string beside it, and,
    /// being same-file, it beat the real cross-file definition every time.
    fn resolve(&self, name: &str, at: Span) -> Option<Span> {
        if !self.names.contains(name) {
            return None;
        }
        let position = at.range.start();
        if let Some(indices) = self.by_file.get(&at.file) {
            if let Some(span) =
                best_same_file(name, position, indices, self.definitions, self.scopes)
            {
                return Some(span);
            }
        }
        self.order
            .iter()
            .filter(|&&file| file != at.file)
            .find_map(|&file| self.later_in_file(name, file))
    }

    /// The first definition of `name` in `file` that is visible outside any block, wherever in
    /// the file it stands.
    fn later_in_file(&self, name: &str, file: FileId) -> Option<Span> {
        if !self.names.contains(name) {
            return None;
        }
        let indices = self.by_file.get(&file)?;
        first_in_file(name, indices, self.definitions, self.scopes)
    }
}

fn best_same_file(
    name: &str,
    position: TextSize,
    indices: &[usize],
    definitions: &[Definition],
    scopes: &FxHashMap<Span, TextRange>,
) -> Option<Span> {
    indices
        .iter()
        .filter_map(|&index| definitions.get(index))
        .filter(|definition| {
            definition.kind != DefinitionKind::ContextAlias
                && definition.name == name
                && definition.span.range.start() <= position
                && scopes
                    .get(&definition.span)
                    .is_none_or(|scope| scope.contains(position))
        })
        .max_by_key(|definition| definition.span.range.start())
        .map(|definition| definition.span)
}

fn first_in_file(
    name: &str,
    indices: &[usize],
    definitions: &[Definition],
    scopes: &FxHashMap<Span, TextRange>,
) -> Option<Span> {
    indices
        .iter()
        .filter_map(|&index| definitions.get(index))
        .filter(|definition| {
            definition.kind != DefinitionKind::ContextAlias
                && definition.name == name
                && !scopes.contains_key(&definition.span)
        })
        .min_by_key(|definition| definition.span.range.start())
        .map(|definition| definition.span)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    fn build_one(source: &str) -> Index {
        let text = Text::from_str(source).expect("valid text");
        let parsed = parse(&text);
        Index::build(&[(FileId::from_raw(0), parsed.syntax())])
    }

    #[test]
    fn an_assignment_is_a_definition() {
        let index = build_one("melody = { c4 d4 }\n");
        assert_eq!(index.definitions().len(), 1);
        assert_eq!(index.definitions()[0].name, "melody");
        assert_eq!(index.definitions()[0].kind, DefinitionKind::Assignment);
    }

    #[test]
    fn block_local_assignments_resolve_inside_their_block_only() {
        let index = build_one(
            "lower = #1\n\\paper { lower = #2 inside = \\lower }\n\\paper { outside = \\lower }\n",
        );
        let definitions: Vec<_> = index.definitions_named("lower").collect();
        let references: Vec<_> = index
            .references()
            .iter()
            .filter(|r| r.name == "lower")
            .collect();
        assert_eq!(references.len(), 2);
        assert_eq!(references[0].resolved, Some(definitions[1].span));
        assert_eq!(references[1].resolved, Some(definitions[0].span));
    }

    #[test]
    fn a_context_alias_is_a_definition_and_not_a_reference() {
        let index = build_one("{ \\new Staff = \"up\" { c4 } }\n");
        assert_eq!(index.definitions().len(), 1);
        assert_eq!(index.definitions()[0].name, "up");
        assert_eq!(index.definitions()[0].kind, DefinitionKind::ContextAlias);
        assert!(index.references().is_empty());
    }

    #[test]
    fn a_zero_argument_bare_command_word_is_a_reference() {
        let index = build_one("melody = { c4 }\n{ \\melody }\n");
        assert_eq!(index.references().len(), 1);
        assert_eq!(index.references()[0].name, "melody");
        assert!(index.references()[0].resolved.is_some());
    }

    #[test]
    fn a_command_word_with_arguments_is_never_indexed_as_a_reference() {
        // `\clef treble` takes an argument, so it is unambiguously a call, never a reference —
        // even though `clef` is never assigned anywhere in this source.
        let index = build_one("{ \\clef treble c4 }\n");
        assert!(index.references().is_empty());
    }

    #[test]
    fn an_unresolved_reference_is_reported_as_data_not_dropped() {
        let index = build_one("{ \\thisIsNotDefinedAnywhere }\n");
        assert_eq!(index.references().len(), 1);
        assert_eq!(index.references()[0].resolved, None);
        assert_eq!(index.unresolved_references().count(), 1);
    }

    #[test]
    fn resolution_prefers_the_most_recent_same_file_definition_at_or_before_the_reference() {
        let index = build_one("melody = { c4 }\nmelody = { d4 }\n{ \\melody }\n");
        assert_eq!(index.definitions().len(), 2);
        assert_eq!(index.references().len(), 1);
        assert_eq!(
            index.references()[0].resolved,
            Some(index.definitions()[1].span)
        );
    }

    #[test]
    fn a_reference_before_any_same_file_definition_still_resolves_across_the_unit() {
        // `melody` is used in file 0 before file 0 defines anything itself, but file 1 (later in
        // unit order) defines it — the deliberately permissive, order-insensitive cross-file rule
        // this module documents.
        let file0 = FileId::from_raw(0);
        let file1 = FileId::from_raw(1);
        let text0 = Text::from_str("{ \\melody }\n").expect("valid text");
        let text1 = Text::from_str("melody = { c4 }\n").expect("valid text");
        let parsed0 = parse(&text0);
        let parsed1 = parse(&text1);
        let index = Index::build(&[(file0, parsed0.syntax()), (file1, parsed1.syntax())]);

        assert_eq!(index.references().len(), 1);
        assert!(index.references()[0].resolved.is_some());
        assert_eq!(index.references()[0].resolved.unwrap().file, file1);
    }

    #[test]
    fn definitions_named_filters_by_name() {
        let index = build_one("a = { c4 }\nb = { d4 }\na = { e4 }\n");
        assert_eq!(index.definitions_named("a").count(), 2);
        assert_eq!(index.definitions_named("nope").count(), 0);
    }

    #[test]
    fn definitions_and_references_are_sorted_by_file_then_position() {
        let index = build_one("z = { c4 }\na = { d4 }\n{ \\z \\a }\n");
        let starts: Vec<TextSize> = index
            .definitions()
            .iter()
            .map(|d| d.span.range.start())
            .collect();
        assert!(starts.windows(2).all(|pair| pair[0] <= pair[1]));
        let ref_starts: Vec<TextSize> = index
            .references()
            .iter()
            .map(|r| r.span.range.start())
            .collect();
        assert!(ref_starts.windows(2).all(|pair| pair[0] <= pair[1]));
    }

    #[test]
    fn a_context_alias_never_answers_a_reference_of_the_same_name() {
        // A piano score's own idiom, with the parts in an `\include`d file: `\new Staff = "upper"`
        // names a *context*, `\upper` refers to the `upper = …` assignment. Both are called
        // "upper" and sit a column apart, so before this rule the alias — same file, therefore
        // preferred — answered the reference, and "go to definition" landed on the quoted string
        // beside it instead of crossing into the file that really defines the music.
        let file0 = FileId::from_raw(0);
        let file1 = FileId::from_raw(1);
        let text0 =
            Text::from_str("\\score { \\new Staff = \"upper\" \\upper }\n").expect("valid text");
        let text1 = Text::from_str("upper = { c4 }\n").expect("valid text");
        let parsed0 = parse(&text0);
        let parsed1 = parse(&text1);
        let index = Index::build(&[(file0, parsed0.syntax()), (file1, parsed1.syntax())]);

        assert_eq!(index.references().len(), 1);
        let resolved = index.references()[0]
            .resolved
            .expect("resolves to the assignment");
        assert_eq!(resolved.file, file1);
    }

    #[test]
    fn a_reference_with_only_a_context_alias_of_that_name_stays_unresolved() {
        // The other half of the same rule: with no assignment anywhere in the unit there is
        // nothing for `\upper` to resolve to, and an unresolved reference is data
        // (`crate::diagnostics::convert` still rules out a builtin before reporting one) — not a
        // reason to fall back on a definition from the other namespace.
        let index = build_one("\\score { \\new Staff = \"upper\" \\upper }\n");
        assert_eq!(index.references().len(), 1);
        assert_eq!(index.references()[0].resolved, None);
    }

    /// The names of the definitions each reference spelled `spelling` resolved to, as the line
    /// the definition starts on.
    fn resolved_lines(source: &str, spelling: &str) -> Vec<Option<usize>> {
        let index = build_one(source);
        index
            .references()
            .iter()
            .filter(|reference| {
                let range = reference.span.range;
                &source[range.start().to_usize()..range.end().to_usize()] == spelling
            })
            .map(|reference| {
                reference.resolved.map(|target| {
                    source[..target.range.start().to_usize()]
                        .matches('\n')
                        .count()
                })
            })
            .collect()
    }

    #[test]
    fn an_identifier_in_an_output_definition_block_is_a_reference() {
        let source = "a = \\layout { }\nb = \\midi { }\nc = \\paper { }\n\
                      \\paper { \\c }\n\\score { { c4 } \\layout { \\a indent = 0 } \\midi { \\b } }\n";
        assert!(parse(&Text::from_str(source).expect("valid text"))
            .errors()
            .is_empty());
        assert_eq!(resolved_lines(source, "\\a"), vec![Some(0)]);
        assert_eq!(resolved_lines(source, "\\b"), vec![Some(1)]);
        assert_eq!(resolved_lines(source, "\\c"), vec![Some(2)]);
    }

    #[test]
    fn an_identifier_after_the_first_item_of_an_output_definition_stays_an_error() {
        let source = "a = \\layout { }\n\\layout { indent = 0 \\a }\n";
        assert_eq!(
            parse(&Text::from_str(source).expect("valid text"))
                .errors()
                .len(),
            1
        );
    }

    #[test]
    fn a_post_event_identifier_is_a_reference() {
        let source = "soft = \\p\n{ c4_\\soft c4^\\soft c4-\\soft }\n";
        assert_eq!(resolved_lines(source, "\\soft"), vec![Some(0); 3]);
    }

    #[test]
    fn an_identifier_inside_embedded_lilypond_is_a_reference() {
        let source = "body = { c4 }\nw = #(if #t #{ \\body #} #{ #body #})\n";
        assert_eq!(resolved_lines(source, "\\body"), vec![Some(0)]);
        assert_eq!(resolved_lines(source, "body"), vec![Some(0)]);
    }

    #[test]
    fn a_call_of_a_user_definition_with_arguments_is_a_reference() {
        let source = "#(define-markup-command (loud layout props text) (markup?) text)\n\
                      \\markup { \\loud \"a\" }\n";
        assert_eq!(resolved_lines(source, "\\loud"), vec![Some(0)]);
    }

    #[test]
    fn scheme_names_resolve_to_scheme_definitions_and_assignments() {
        let source = "#(define part 'score)\n#(define (twice x) (* 2 x))\nsize = 3\n\
                      { \\keepWithTag #part c4 }\n#(display (twice size))\nv = \\part\n";
        assert_eq!(resolved_lines(source, "part"), vec![Some(0)]);
        assert_eq!(resolved_lines(source, "twice"), vec![Some(1)]);
        assert_eq!(resolved_lines(source, "size"), vec![Some(2)]);
        assert_eq!(resolved_lines(source, "\\part"), vec![Some(0)]);
    }

    #[test]
    fn a_scheme_definition_is_listed_apart_from_assignments() {
        let index = build_one("a = 1\n#(begin (define b 2))\n#(define (f) (define c 3) c)\n");
        let names = |definitions: &[Definition]| {
            definitions
                .iter()
                .map(|definition| definition.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(index.definitions()), vec!["a"]);
        assert_eq!(names(index.scheme_definitions()), vec!["b", "f"]);
    }

    #[test]
    fn a_scheme_body_may_name_a_definition_that_comes_later() {
        let source = "#(define (first) (second))\n#(define (second) 2)\n";
        assert_eq!(resolved_lines(source, "second"), vec![Some(1)]);
    }

    #[test]
    fn scheme_locals_and_quoted_data_are_not_references() {
        let source = "m = { c4 }\nn = 1\no = 2\n\
                      #(define (f m) m)\n\
                      g = #(define-music-function (m) (ly:music?) #{ $m #m #})\n\
                      #(let ((n 2)) n)\n#(lambda (o) o)\n\
                      #(list 'm '(n o) `(m n))\n";
        assert!(build_one(source).references().is_empty());
    }

    #[test]
    fn an_unquoted_name_in_a_quasiquotation_is_a_reference() {
        let source = "n = 1\n#(display `(n ,n))\n";
        assert_eq!(resolved_lines(source, "n"), vec![Some(0)]);
    }

    #[test]
    fn a_markup_command_is_not_captured_by_a_music_variable_of_the_same_name() {
        let source = "bold = { c4 }\n\\markup { \\bold { x } }\n";
        assert!(build_one(source).references().is_empty());
    }

    #[test]
    fn a_markup_variable_used_inside_markup_is_a_reference() {
        let source = "body = \\markuplist { a b }\ntitle = \"t\"\n\\markup { \\body \\title }\n";
        assert_eq!(resolved_lines(source, "\\body"), vec![Some(0)]);
        assert_eq!(resolved_lines(source, "\\title"), vec![Some(1)]);
    }

    #[test]
    fn deeply_nested_and_unbalanced_scheme_is_indexed_without_recursion() {
        let nested = format!("#{}{}\n", "(".repeat(200_000), "'".repeat(200_000));
        assert!(build_one(&nested).references().is_empty());
        let _ = build_one("#(define (\n#(let ((\n#{ \\x $ #}\n");
    }
}
