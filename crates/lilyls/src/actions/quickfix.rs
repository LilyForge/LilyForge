// SPDX-License-Identifier: MIT OR Apache-2.0

//! Quick fixes from every diagnostic's own `SuggestedFix`es (`lilycore::diagnostic`) — including
//! the name-correction fixes `lilyparse::diagnostics::convert::unknown_name_diagnostic` now
//! attaches — surfaced verbatim, never reinvented here.

use lilycore::diagnostic::Applicability;
use lilycore::span::TextRange;

use super::ActionContext;

/// Whether `diagnostic_range` and `requested` should be considered "the same place" for
/// offering a quick fix — `TextRange::intersects` alone treats two zero-width ranges (the common
/// case: a cursor with no selection, or an insertion-point diagnostic like the missing-`\version`
/// one) as never intersecting, which would make quick fixes unreachable for exactly the
/// unselected-cursor case most editors send.
fn relevant(diagnostic_range: TextRange, requested: TextRange) -> bool {
    diagnostic_range.contains_inclusive(requested.start())
        || requested.contains_inclusive(diagnostic_range.start())
}

/// Every `SuggestedFix` on every diagnostic whose primary span intersects `ctx.range`, as a
/// `quickfix`-kind [`lsp_types::CodeAction`], `isPreferred` set exactly when
/// [`Applicability::MachineApplicable`] says the fix is safe to apply without review.
pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let Some(diagnostics) = ctx.server.merged_diagnostics(ctx.file, ctx.path, ctx.token) else {
        return Vec::new();
    };

    let mut actions = Vec::new();
    for diagnostic in &diagnostics {
        if !relevant(diagnostic.primary.range, ctx.range) {
            continue;
        }

        let Some(lsp_diagnostic) = ctx.server.to_lsp_diagnostic(diagnostic, ctx.encoding) else {
            continue;
        };

        for fix in &diagnostic.fixes {
            let Ok(by_file) = fix.edits_by_file() else {
                continue;
            };
            #[allow(clippy::mutable_key_type)]
            let mut changes = std::collections::HashMap::new();
            let mut ok = true;
            for (edit_file, edits) in by_file {
                let Some(edit_path) = ctx.server.workspace.vfs().path(edit_file) else {
                    ok = false;
                    break;
                };
                let Some(edit_text) = ctx.server.workspace.vfs().contents(edit_file).ok() else {
                    ok = false;
                    break;
                };
                let Ok(edit_uri) = crate::negotiate::vfs_path_to_uri(edit_path) else {
                    ok = false;
                    break;
                };
                let mut lsp_edits = Vec::new();
                for text_edit in &edits {
                    let Some(range) = crate::negotiate::text_range_to_lsp_range(
                        &edit_text,
                        text_edit.range,
                        ctx.encoding,
                    ) else {
                        ok = false;
                        break;
                    };
                    lsp_edits.push(lsp_types::TextEdit {
                        range,
                        new_text: text_edit.new_text.clone(),
                    });
                }
                changes.insert(edit_uri, lsp_edits);
            }
            if !ok {
                continue;
            }

            actions.push(lsp_types::CodeAction {
                title: fix.title.clone(),
                kind: Some(lsp_types::CodeActionKind::QUICKFIX),
                diagnostics: Some(vec![lsp_diagnostic.clone()]),
                edit: Some(lsp_types::WorkspaceEdit {
                    changes: Some(changes),
                    document_changes: None,
                    change_annotations: None,
                }),
                command: None,
                is_preferred: Some(fix.applicability == Applicability::MachineApplicable),
                disabled: None,
                data: None,
            });
        }
    }
    actions
}
