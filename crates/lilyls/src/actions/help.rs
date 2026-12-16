// SPDX-License-Identifier: MIT OR Apache-2.0

//! Contextual documentation/reference code action.
//!
//! The action carries no edit. It names the same opaque local help target hover and diagnostics
//! use, as a client command; LilyForge registers that command and a third-party client can do the
//! same without the transport-neutral server depending on any UI implementation.

use super::ActionContext;

/// Offer one help action for the parsed token at the request position when either the selected
/// builtin database recognises it or it is an unknown backslash command that can honestly be
/// searched in the installed manuals.
pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let Ok(text) = ctx.server.workspace.vfs().contents(ctx.file) else {
        return Vec::new();
    };
    let db = crate::server::builtin_db_for_text(&text);
    let snapshot = ctx.server.host.snapshot();
    let Some(parse) = snapshot.parse(ctx.file, ctx.token) else {
        return Vec::new();
    };
    let Some(token) = crate::cst::token_at_offset(&parse.syntax(), ctx.range.start()) else {
        return Vec::new();
    };
    let root = crate::navigation::compilation_root_for(ctx.server, ctx.file, ctx.path, ctx.token);
    let Some(index) = snapshot.index(root, ctx.token) else {
        return Vec::new();
    };
    if crate::help::user_definition_at(&index, ctx.file, &token, db).is_some() {
        return Vec::new();
    }
    let Some(target) = crate::help::target_for_token_or_command(db, &token) else {
        return Vec::new();
    };

    vec![lsp_types::CodeAction {
        title: target.action_title(),
        kind: Some(lsp_types::CodeActionKind::QUICKFIX),
        diagnostics: None,
        edit: None,
        command: Some(lsp_types::Command {
            title: target.action_title(),
            command: crate::help::OPEN_HELP_COMMAND.to_owned(),
            arguments: Some(vec![target.json()]),
        }),
        is_preferred: Some(false),
        disabled: None,
        data: Some(target.json()),
    }]
}
