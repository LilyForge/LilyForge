// SPDX-License-Identifier: MIT OR Apache-2.0

//! Symbol tables and assignment scope.
//!
//! # Scope, stated plainly
//!
//! This module answers "where was `name` assigned, and what is the most recent assignment visible
//! at a given position?" — the identifier-*definition* half of a symbol table. It does not resolve
//! a `\name` *reference* back to its assignment: the AST has no dedicated node for an identifier
//! reference (a bare `\foo` surfaces as a zero-argument [`crate::ast::MusicFunctionCall`] or a bare
//! command word, indistinguishable at the syntax layer from an unknown command — see that layer's
//! own honest-fallback design), so resolving a reference is a lookup a caller performs by name
//! against [`SymbolTable::resolve_active_at`] itself, not a link this crate's tree already carries.

use lilycore::span::TextSize;

use crate::ast::{Assignment, AstNode};
use crate::syntax::{SyntaxKind, SyntaxNode};

/// Where one assignment sits, structurally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AssignmentScope {
    /// A direct child of the source file.
    TopLevel,
    /// Inside a `\header { … }` block.
    Header,
    /// Inside a `\layout { … }` block.
    Layout,
    /// Inside a `\paper { … }` block.
    Paper,
    /// Inside a `\midi { … }` block.
    Midi,
    /// Inside a `\context { … }` block (nested in `\layout`/`\midi`).
    ContextDef,
    /// Inside a `\with { … }` block.
    With,
    /// Anywhere else (inside music, inside a `\score`, …).
    Nested,
}

/// One `identifier = value` assignment.
#[derive(Debug, Clone)]
pub struct SymbolEntry {
    /// The assigned identifier.
    pub name: String,
    /// The full span of the assignment.
    pub span: TextSize,
    /// Where it sits, structurally.
    pub scope: AssignmentScope,
}

/// Every assignment in one file, in source order.
#[derive(Debug, Clone, Default)]
pub struct SymbolTable {
    /// Every assignment, in source order.
    pub assignments: Vec<SymbolEntry>,
}

impl SymbolTable {
    /// Build the table for `root`.
    #[must_use]
    pub fn build(root: &SyntaxNode) -> Self {
        let mut assignments: Vec<SymbolEntry> = root
            .descendants()
            .filter_map(Assignment::cast)
            .filter_map(|assignment| {
                let name = assignment.name()?.text().to_owned();
                let span = assignment.syntax().text_range().start();
                let scope = enclosing_scope(assignment.syntax());
                Some(SymbolEntry { name, span, scope })
            })
            .collect();
        assignments.sort_by_key(|entry| entry.span);
        Self { assignments }
    }

    /// The most recent assignment of `name` at or before `position`, if any.
    #[must_use]
    pub fn resolve_active_at(&self, name: &str, position: TextSize) -> Option<&SymbolEntry> {
        self.assignments
            .iter()
            .rev()
            .find(|entry| entry.name == name && entry.span <= position)
    }

    /// Every assignment of `name`, in source order.
    pub fn all_assignments_of<'a>(
        &'a self,
        name: &'a str,
    ) -> impl Iterator<Item = &'a SymbolEntry> + 'a {
        self.assignments
            .iter()
            .filter(move |entry| entry.name == name)
    }
}

fn enclosing_scope(node: &SyntaxNode) -> AssignmentScope {
    let mut current = node.parent();
    while let Some(ancestor) = current {
        match ancestor.kind() {
            SyntaxKind::HeaderBlock => return AssignmentScope::Header,
            SyntaxKind::LayoutBlock => return AssignmentScope::Layout,
            SyntaxKind::PaperBlock => return AssignmentScope::Paper,
            SyntaxKind::MidiBlock => return AssignmentScope::Midi,
            SyntaxKind::ContextDefBlock => return AssignmentScope::ContextDef,
            SyntaxKind::WithBlock => return AssignmentScope::With,
            SyntaxKind::SourceFile => return AssignmentScope::TopLevel,
            _ => current = ancestor.parent(),
        }
    }
    AssignmentScope::TopLevel
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::text::Text;

    use super::*;
    use crate::parser::parse;

    #[test]
    fn a_top_level_assignment_is_recorded() {
        let text = Text::from_str("melody = { c4 d4 }\n").expect("valid text");
        let parse_result = parse(&text);
        let table = SymbolTable::build(&parse_result.syntax());
        assert_eq!(table.assignments.len(), 1);
        assert_eq!(table.assignments[0].name, "melody");
        assert_eq!(table.assignments[0].scope, AssignmentScope::TopLevel);
    }

    #[test]
    fn a_header_field_is_scoped_to_header() {
        let text = Text::from_str("\\header { title = \"Test\" }\n").expect("valid text");
        let parse_result = parse(&text);
        let table = SymbolTable::build(&parse_result.syntax());
        assert_eq!(table.assignments.len(), 1);
        assert_eq!(table.assignments[0].scope, AssignmentScope::Header);
    }

    #[test]
    fn resolution_finds_the_most_recent_prior_assignment() {
        let source = "melody = { c4 }\nmelody = { d4 }\n";
        let text = Text::from_str(source).expect("valid text");
        let parse_result = parse(&text);
        let table = SymbolTable::build(&parse_result.syntax());
        let end = TextSize::from(u32::try_from(source.len()).unwrap_or(u32::MAX));
        let resolved = table
            .resolve_active_at("melody", end)
            .expect("an assignment exists");
        assert_eq!(resolved.span, table.assignments[1].span);
    }

    #[test]
    fn an_unassigned_name_resolves_to_nothing() {
        let text = Text::from_str("melody = { c4 }\n").expect("valid text");
        let parse_result = parse(&text);
        let table = SymbolTable::build(&parse_result.syntax());
        assert!(table
            .resolve_active_at("nosuch", TextSize::from(1000))
            .is_none());
    }
}
