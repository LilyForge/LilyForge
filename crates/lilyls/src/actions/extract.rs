// SPDX-License-Identifier: MIT OR Apache-2.0

//! Extract/inline variable, built on `lilyparse::transform`.
//!
//! **Extract**: the selected music becomes a new top-level assignment, inserted before the
//! top-level item it came from, and the selection is replaced with a reference to it. The name is
//! the first of `extracted`, `extractedA`, `extractedB`, … that is free — letters only, because a
//! LilyPond identifier is letters only (`extracted2`, which this action once proposed, is not one).
//!
//! **Inline**: the reference at the cursor is replaced with the definition's value, and the
//! definition is removed when that was its only use. A value that is not one self-delimiting
//! expression, or that would mean something different at the reference, is offered disabled with
//! the framework's reason rather than inlined.

use lilyparse::transform::{Operation, RefusalKind};

use super::transform::{action, planned_or_refused};
use super::ActionContext;

pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let mut actions = Vec::new();
    actions.extend(extract_variable(ctx));
    actions.extend(inline_variable(ctx));
    actions
}

fn extract_variable(ctx: &ActionContext<'_>) -> Option<lsp_types::CodeAction> {
    if ctx.range.is_empty() {
        return None;
    }
    let names = std::iter::once("extracted".to_owned())
        .chain(('A'..='Z').map(|suffix| format!("extracted{suffix}")));
    for name in names {
        match planned_or_refused(ctx, &Operation::ExtractVariable { name })? {
            Ok(planned) => {
                return action(
                    ctx,
                    &planned,
                    "Extract variable",
                    lsp_types::CodeActionKind::REFACTOR_EXTRACT,
                )
            }
            Err(refusal) if refusal.kind == RefusalKind::InvalidParameter => {}
            Err(_) => return None,
        }
    }
    None
}

fn inline_variable(ctx: &ActionContext<'_>) -> Option<lsp_types::CodeAction> {
    let planned = match planned_or_refused(
        ctx,
        &Operation::InlineVariable {
            remove_definition: true,
        },
    )? {
        Err(refusal) if refusal.code == "transform.refused.still-used" => planned_or_refused(
            ctx,
            &Operation::InlineVariable {
                remove_definition: false,
            },
        )?,
        other => other,
    };
    match planned {
        Ok(planned) => {
            let title = planned.title.replace("Inline `\\", "Inline variable `");
            action(
                ctx,
                &planned,
                &title,
                lsp_types::CodeActionKind::REFACTOR_INLINE,
            )
        }
        Err(refusal) if refusal.code == "transform.refused.not-delimited" => {
            Some(lsp_types::CodeAction {
                title: "Inline variable".to_owned(),
                kind: Some(lsp_types::CodeActionKind::REFACTOR_INLINE),
                diagnostics: None,
                edit: None,
                command: None,
                is_preferred: Some(false),
                disabled: Some(lsp_types::CodeActionDisabled {
                    reason: refusal.message,
                }),
                data: None,
            })
        }
        Err(_) => None,
    }
}
