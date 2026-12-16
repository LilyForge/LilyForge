// SPDX-License-Identifier: MIT OR Apache-2.0

//! Move an in-context `\override` into the enclosing `\score`'s `\layout` block, preserving its
//! effective scope — never broadening what it applies to.
//!
//! # What "preserving effective scope" is checked against
//!
//! `\layout { \context { \Type \override Grob.property = value } }` applies to **every** instance
//! of `\Type` in the score, not to the one `\new Type { ... }` block the `\override` was originally
//! written inside. Relocating it is therefore only meaning-preserving when the score has **exactly
//! one** instance of that context type — verified here by counting `ContextTree` nodes of the same
//! type, not assumed. Every other shape (zero or ambiguous context, an existing `\layout` block
//! already present — merging into one correctly needs to parse its existing `\context { }`
//! sub-blocks, which this action does not attempt — or no enclosing `\score` at all) declines
//! rather than guesses.

use lilycore::span::TextRange;
use lilyparse::semantic::{collect_override_sites, ContextTree, OverrideKind};
use lilyparse::syntax::SyntaxKind;

use super::ActionContext;
use crate::negotiate;

pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    move_override_into_layout(ctx).into_iter().collect()
}

fn move_override_into_layout(ctx: &ActionContext<'_>) -> Option<lsp_types::CodeAction> {
    let cancel = lilycore::cancel::CancellationToken::new();
    let snapshot = ctx.server.host.snapshot();
    let parse = snapshot.parse(ctx.file, &cancel)?;
    let root = parse.syntax();
    let db = crate::server::builtin_db();
    let tree = ContextTree::build(&root, db);
    let sites = collect_override_sites(&root, &tree);

    let site = sites.iter().find(|site| {
        site.kind == OverrideKind::Override && site.scope.contains_inclusive(ctx.range.start())
    })?;

    let context_type = site.context.context_type.clone()?;
    site.context.node?; // must be inside a real, explicit context instance — see module docs.
    let matching_instances = tree
        .nodes
        .iter()
        .filter(|node| node.context_type.as_deref() == Some(context_type.as_str()))
        .count();
    if matching_instances != 1 {
        return None; // ambiguous: more than one instance of this context type in the score.
    }

    let override_token = crate::cst::token_at_offset(&root, site.scope.start())?;
    let mut current = override_token.parent();
    let score_block = loop {
        let node = current?;
        if node.kind() == SyntaxKind::ScoreBlock {
            break node;
        }
        current = node.parent();
    };
    if score_block
        .children()
        .any(|child| child.kind() == SyntaxKind::LayoutBlock)
    {
        return None; // an existing \layout block would need real merging — decline, not guess.
    }

    let text = ctx.server.workspace.vfs().contents(ctx.file).ok()?;
    let override_text = text.slice(site.scope)?;
    let closing_brace = score_block.last_token()?;
    if closing_brace.kind() != SyntaxKind::RBrace {
        return None;
    }
    let insert_offset = closing_brace.text_range().start();

    let layout_text = format!(
        "  \\layout {{\n    \\context {{\n      \\{context_type}\n      {override_text}\n    }}\n  }}\n"
    );

    let removal_range = extend_through_trailing_newline(&text, site.scope)?;
    let mut edits = vec![lilycore::text::TextEdit::deletion(removal_range)];
    edits.push(lilycore::text::TextEdit::insertion(
        insert_offset,
        layout_text,
    ));

    let mut lsp_edits = Vec::new();
    for edit in edits {
        let range = negotiate::text_range_to_lsp_range(&text, edit.range, ctx.encoding)?;
        lsp_edits.push(lsp_types::TextEdit {
            range,
            new_text: edit.new_text,
        });
    }

    Some(lsp_types::CodeAction {
        title: format!("Move \\override into \\layout \\context {{ \\{context_type} }}"),
        kind: Some(lsp_types::CodeActionKind::REFACTOR_REWRITE),
        diagnostics: None,
        edit: Some(super::single_file_edit(ctx.uri, lsp_edits)),
        command: None,
        is_preferred: Some(false),
        disabled: None,
        data: None,
    })
}

fn extend_through_trailing_newline(
    text: &lilycore::text::Text,
    range: TextRange,
) -> Option<TextRange> {
    let after = text.slice(TextRange::new(range.end(), text.len()).ok()?)?;
    if after.starts_with('\n') {
        let new_end = range.end().checked_add(1.into())?;
        return TextRange::new(range.start(), new_end).ok();
    }
    Some(range)
}
