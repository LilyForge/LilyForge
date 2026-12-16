// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `convert-ly` code action: offered when `lilyparse`'s outdated-`\version` diagnostic
//! (`lilyparse::diagnostics::catalogue::OUTDATED_VERSION`) applies, executing the real conversion
//! (`lilybuild::suggest_conversion`/`apply_conversion`) rather than a native reimplementation.
//!
//! # Why this is a `Command`, not an `edit`
//!
//! `lilybuild::suggest_conversion`/`apply_conversion` run the real `convert-ly` as an external
//! process against a file on disk, and need a resolved toolchain (`lilytool::Toolchain`) to find
//! it — `LanguageServer` has neither a toolchain resolution nor any process-spawning capability of
//! its own (`docs/ARCHITECTURE.md` §8: this crate does CPU-bound, in-memory queries only, never
//! process I/O), and both functions read/write the file *on disk*, not this crate's `Vfs` overlay,
//! so even a resolved toolchain here would silently ignore unsaved edits. This action is therefore
//! a [`lsp_types::Command`] (`lilyforge.convertLy`) for whichever driver owns a toolchain and a
//! process launcher — `apps/lilyls-server`, which already needs both for real builds — to execute,
//! exactly the same "declare here, execute where the capability lives" split
//! `crate::extensions::build_status` already uses for `lilybuild::Scheduler`.

use lilyparse::diagnostics::catalogue::OUTDATED_VERSION;

use super::ActionContext;

/// The registered command name `apps/lilyls-server` must handle. Re-exported at the crate root
/// (`lilyls::CONVERT_LY_COMMAND`) since a transport in another crate needs to name it too.
pub const COMMAND: &str = "lilyforge.convertLy";

pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let Some(diagnostics) = ctx.server.merged_diagnostics(ctx.file, ctx.path, ctx.token) else {
        return Vec::new();
    };
    let outdated = diagnostics.iter().any(|diagnostic| {
        diagnostic.code == OUTDATED_VERSION
            && (diagnostic
                .primary
                .range
                .contains_inclusive(ctx.range.start())
                || ctx
                    .range
                    .contains_inclusive(diagnostic.primary.range.start()))
    });
    if !outdated {
        return Vec::new();
    }

    vec![lsp_types::CodeAction {
        title: "Run convert-ly to update this file's \\version".to_owned(),
        kind: Some(lsp_types::CodeActionKind::new("source.fixAll.convertLy")),
        diagnostics: None,
        edit: None,
        command: Some(lsp_types::Command::new(
            "Run convert-ly".to_owned(),
            COMMAND.to_owned(),
            Some(vec![serde_json::json!(ctx.uri.as_str())]),
        )),
        is_preferred: Some(false),
        disabled: None,
        data: None,
    }]
}
