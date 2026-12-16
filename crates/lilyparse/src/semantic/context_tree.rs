// SPDX-License-Identifier: MIT OR Apache-2.0

//! [`ContextTree`]: the statically inferred context nesting.
//!
//! # Scope, stated plainly
//!
//! This is the **syntactic** nesting of explicit `\new`/`\context` constructs in the AST, checked
//! against the real, extracted `accepts`/`default-child` relationships in [`BuiltinDb`]. It is not
//! a simulation of LilyPond's full context-creation algorithm: context sharing by name (two
//! `\new Staff = "up"` referring to the same running context from different points in the source),
//! and any auto-creation heuristic beyond a `default-child` chain, are not modelled. Where the
//! database does not recognise a context type at all, or a nesting the database's `accepts` list
//! does not list, that is represented as data ([`Nesting::UnknownContextType`],
//! [`Nesting::Unexpected`]) for [`crate::diagnostics`] to turn into a diagnostic — never guessed
//! at, and never silently accepted either.

use lilycore::span::TextRange;

use crate::ast::{AstNode, NewContext};
use crate::builtins::BuiltinDb;
use crate::syntax::{SyntaxKind, SyntaxNode};

/// One `\new`/`\context` construct in the source.
#[derive(Debug, Clone)]
pub struct ContextNode {
    /// The context type word (`Staff`, `Voice`, …), or `None` if the construct did not recover
    /// enough to have one.
    pub context_type: Option<String>,
    /// The context's explicit name (`\new Staff = "up"`), if given.
    pub name: Option<String>,
    /// The full span of the `\new`/`\context` construct.
    pub span: TextRange,
    /// The index, in [`ContextTree::nodes`], of the nearest enclosing explicit context, or `None`
    /// at the top level.
    pub parent: Option<usize>,
    /// How this node's type relates to what its parent's [`ContextDefinition::accepts`] declares.
    ///
    /// [`ContextDefinition::accepts`]: crate::builtins::schema::ContextDefinition::accepts
    pub nesting: Nesting,
}

/// How one context's declared type relates to its parent's declared `accepts` list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Nesting {
    /// There is no enclosing explicit context to check against (this node is at the top level of
    /// its compilation unit, or its own or its parent's type did not resolve at all).
    NoParentToCheck,
    /// The parent's `accepts` list names this context's type.
    Accepted,
    /// The parent's `accepts` list does not name this context's type — represented as data, not an
    /// error: the diagnostic layer decides whether this is a mistake or a construct the database's
    /// `accepts` list is simply incomplete about.
    Unexpected,
    /// This node's own context type is not one [`BuiltinDb`] recognises at all — a user-defined
    /// context, or one this crate's embedded database's version does not know.
    UnknownContextType(String),
    /// The parent's context type is not one [`BuiltinDb`] recognises, so nothing can be checked.
    ParentTypeUnknown(String),
}

/// The statically inferred context nesting for one file.
#[derive(Debug, Clone, Default)]
pub struct ContextTree {
    /// Every explicit `\new`/`\context` node found, in source order.
    pub nodes: Vec<ContextNode>,
}

impl ContextTree {
    /// Build the tree for `root`, checking nesting against `db`.
    #[must_use]
    pub fn build(root: &SyntaxNode, db: &BuiltinDb) -> Self {
        let mut new_contexts: Vec<(TextRange, NewContext)> = root
            .descendants()
            .filter_map(NewContext::cast)
            .map(|new_context| (new_context.syntax().text_range(), new_context))
            .collect();
        new_contexts.sort_by_key(|(range, _)| range.start());

        // A node's own span identifies it uniquely enough to resolve `enclosing_context` back to
        // an index below, since the parser's tree has no two constructs sharing one span.
        let span_to_index: std::collections::BTreeMap<(u32, u32), usize> = new_contexts
            .iter()
            .enumerate()
            .map(|(index, (range, _))| ((range.start().to_u32(), range.end().to_u32()), index))
            .collect();

        let mut nodes = Vec::with_capacity(new_contexts.len());
        for (span, new_context) in &new_contexts {
            let context_type = new_context
                .context_type()
                .map(|token| token.text().to_owned());
            let name = new_context.name().map(|literal| literal.value());
            let parent_span =
                enclosing_context(new_context.syntax()).map(|ancestor| ancestor.text_range());
            let parent = parent_span.and_then(|range| {
                span_to_index
                    .get(&(range.start().to_u32(), range.end().to_u32()))
                    .copied()
            });

            let nesting = classify_nesting(
                db,
                parent.map(|index: usize| &nodes[index]),
                context_type.as_deref(),
            );

            nodes.push(ContextNode {
                context_type,
                name,
                span: *span,
                parent,
                nesting,
            });
        }

        Self { nodes }
    }

    /// The chain of context types created implicitly when music appears directly inside
    /// `starting_from` with no explicit `\new`/`\context` — walking `default_child` until a
    /// `Bottom` context (one with no `default_child` of its own) is reached.
    ///
    /// An empty result means `starting_from` is itself a `Bottom` context, or is not one `db`
    /// recognises at all.
    #[must_use]
    pub fn implicit_chain(db: &BuiltinDb, starting_from: &str) -> Vec<String> {
        let mut chain = Vec::new();
        let mut current = starting_from.to_owned();
        // Bounded defensively: a real context hierarchy is a handful of levels deep, and a
        // corrupt/cyclic database entry must not hang this call.
        for _ in 0..32 {
            let Some(definition) = db.context(&current) else {
                break;
            };
            let Some(child) = &definition.default_child else {
                break;
            };
            if chain.contains(child) {
                break;
            }
            chain.push(child.clone());
            current = child.clone();
        }
        chain
    }
}

fn classify_nesting(
    db: &BuiltinDb,
    parent: Option<&ContextNode>,
    context_type: Option<&str>,
) -> Nesting {
    let Some(context_type) = context_type else {
        return Nesting::NoParentToCheck;
    };
    if db.context(context_type).is_none() {
        return Nesting::UnknownContextType(context_type.to_owned());
    }
    let Some(parent) = parent else {
        return Nesting::NoParentToCheck;
    };
    let Some(parent_type) = parent.context_type.as_deref() else {
        return Nesting::NoParentToCheck;
    };
    let Some(parent_definition) = db.context(parent_type) else {
        return Nesting::ParentTypeUnknown(parent_type.to_owned());
    };
    if parent_definition
        .accepts
        .iter()
        .any(|accepted| accepted == context_type)
    {
        Nesting::Accepted
    } else {
        Nesting::Unexpected
    }
}

/// The nearest ancestor of `node` (not `node` itself) that is a `\new`/`\context` construct.
pub(crate) fn enclosing_context(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        if ancestor.kind() == SyntaxKind::NewContextExpr {
            return Some(ancestor);
        }
        current = ancestor.parent();
    }
    None
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::builtins::BuiltinDbVersion;
    use crate::parser::parse;

    fn db() -> &'static BuiltinDb {
        BuiltinDb::for_version(BuiltinDbVersion::new(2, 26, 0)).expect("2.26.0 is embedded")
    }

    #[test]
    fn a_voice_nested_in_a_staff_is_accepted() {
        let source = "{ \\new Staff { \\new Voice { c4 } } }\n";
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let tree = ContextTree::build(&parse_result.syntax(), db());

        assert_eq!(tree.nodes.len(), 2);
        let staff = &tree.nodes[0];
        assert_eq!(staff.context_type.as_deref(), Some("Staff"));
        assert_eq!(staff.nesting, Nesting::NoParentToCheck);
        let voice = &tree.nodes[1];
        assert_eq!(voice.context_type.as_deref(), Some("Voice"));
        assert_eq!(voice.parent, Some(0));
        assert_eq!(voice.nesting, Nesting::Accepted);
    }

    #[test]
    fn an_unknown_context_type_is_reported_as_data() {
        let source = "{ \\new TotallyMadeUpContext { c4 } }\n";
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let tree = ContextTree::build(&parse_result.syntax(), db());

        assert_eq!(tree.nodes.len(), 1);
        assert_eq!(
            tree.nodes[0].nesting,
            Nesting::UnknownContextType("TotallyMadeUpContext".to_owned())
        );
    }

    #[test]
    fn the_implicit_chain_from_score_ends_at_a_bottom_context() {
        let chain = ContextTree::implicit_chain(db(), "Staff");
        assert!(!chain.is_empty(), "Staff must have a default child");
        assert_eq!(chain.last().map(String::as_str), Some("Voice"));
    }

    #[test]
    fn an_unknown_starting_context_yields_an_empty_chain() {
        assert!(ContextTree::implicit_chain(db(), "NoSuchContext").is_empty());
    }
}
