// SPDX-License-Identifier: MIT OR Apache-2.0

//! Convert relative ↔ absolute, built on `lilyparse::transform`.
//!
//! The conversion itself — which octave marks each note needs, and when to decline — now lives in
//! the transformation framework, where the CLI reaches it too and where every plan is verified by
//! re-analysing the edited source. What this module keeps is the code-action surface: the same
//! titles, and the same rule that a construct the conversion cannot prove safe (a variable read
//! in the octave mode around it, `\transpose` inside the block, Scheme-generated music) offers no
//! conversion at all rather than one that is silently wrong for part of the block.

use lilyparse::transform::Operation;

use super::transform::{action, plan_at};
use super::ActionContext;

pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let mut actions = Vec::new();
    if let Some(planned) = plan_at(ctx, &Operation::ToAbsolute) {
        let title = planned.title.replace('`', "");
        actions.extend(action(
            ctx,
            &planned,
            &title,
            lsp_types::CodeActionKind::REFACTOR_REWRITE,
        ));
    }
    if let Some(planned) = plan_at(ctx, &Operation::ToRelative { reference: None }) {
        actions.extend(action(
            ctx,
            &planned,
            "Convert to \\relative",
            lsp_types::CodeActionKind::REFACTOR_REWRITE,
        ));
    }
    actions
}
