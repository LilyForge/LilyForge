// SPDX-License-Identifier: MIT OR Apache-2.0

//! Code actions over `lilyparse::transform`.
//!
//! The parameterless transformations are offered as code actions whose edit is the plan's own
//! edits. A plan is offered only when its verification *agreed* with the transformation; a plan
//! re-analysis could not confirm is offered disabled, carrying the reason, so the editor shows
//! why it is not applicable instead of silently hiding it. A refusal offers nothing: most
//! transformations do not apply to most cursor positions, and listing every refusal would bury
//! the ones that do. Transformations that need parameters are the IDE's dialog, not code actions.

use lilycore::vfs::VfsPath;
use lilyparse::transform::{
    collect_unit, newest_embedded, plan, resolve_include_path, select_database, Operation,
    TransformDocument, TransformInput, TransformPlan, UnitSource, Verification,
};

use super::ActionContext;
use crate::negotiate;

/// The documents the action's file belongs to, the compilation root first, and the index of the
/// action's own file among them.
fn documents(ctx: &ActionContext<'_>) -> Option<(Vec<TransformDocument>, usize)> {
    let cancel = lilycore::cancel::CancellationToken::new();
    let vfs = ctx.server.workspace.vfs();
    let root_file =
        crate::navigation::compilation_root_for(ctx.server, ctx.file, ctx.path, &cancel);
    let entry = vfs
        .path(root_file)
        .cloned()
        .unwrap_or_else(|| ctx.path.clone());
    let project_root = ctx
        .server
        .workspace
        .project_containing(ctx.path)
        .map(|project| project.root().clone())
        .or_else(|| ctx.path.parent())?;

    let read = |key: &str| -> Option<String> {
        let path = VfsPath::new(key).ok()?;
        if let Some(id) = vfs.existing_file_id(&path) {
            if let Ok(text) = vfs.contents(id) {
                return Some(text.to_string());
            }
        }
        String::from_utf8(vfs.filesystem().read(&path).ok()?).ok()
    };
    let exists = |key: &str| {
        VfsPath::new(key).is_ok_and(|path| {
            vfs.existing_file_id(&path).is_some() || vfs.filesystem().exists(&path)
        })
    };
    let resolve = |entry: &str, from: &str, include: &str| {
        resolve_include_path(from, include, Some(entry), &exists)
    };
    let owned = |key: &str| VfsPath::new(key).is_ok_and(|path| path.starts_with(&project_root));
    let source = UnitSource {
        read: &read,
        resolve: &resolve,
        owned: &owned,
    };
    // The same unit the CLI and the IDE plan in; the language server knows no toolchain, so the
    // release is the entry's `\version` or the newest embedded one.
    let newest = newest_embedded()?;
    collect_unit(&[entry.as_str()], ctx.path.as_str(), &source, newest)
}

/// The release a unit is read with: the policy every surface shares, without a toolchain.
fn database(documents: &[TransformDocument]) -> Option<&'static lilyparse::builtins::BuiltinDb> {
    select_database(&documents.first()?.text, &|| None).map(|selection| selection.db)
}

/// Plan `operation` at the action's range, dropping a refusal.
pub(crate) fn plan_at(ctx: &ActionContext<'_>, operation: &Operation) -> Option<TransformPlan> {
    planned_or_refused(ctx, operation)?.ok()
}

/// Plan `operation` at the action's range; `None` when the document cannot be read.
pub(crate) fn planned_or_refused(
    ctx: &ActionContext<'_>,
    operation: &Operation,
) -> Option<Result<TransformPlan, lilyparse::transform::Refusal>> {
    let (documents, document) = documents(ctx)?;
    let db = database(&documents)?;
    let vfs = ctx.server.workspace.vfs();
    let exists = |key: &str| {
        VfsPath::new(key).is_ok_and(|path| {
            vfs.existing_file_id(&path).is_some() || vfs.filesystem().exists(&path)
        })
    };
    let entry = documents[0].key.clone();
    let resolve =
        |from: &str, include: &str| resolve_include_path(from, include, Some(&entry), &exists);
    Some(plan(
        TransformInput {
            documents: &documents,
            entry: 0,
            document,
            selection: ctx.range,
            db,
            resolve_include: &resolve,
        },
        operation,
    ))
}

/// The code action for a plan: its edits, or disabled with the reason re-analysis gave.
pub(crate) fn action(
    ctx: &ActionContext<'_>,
    planned: &TransformPlan,
    title: &str,
    kind: lsp_types::CodeActionKind,
) -> Option<lsp_types::CodeAction> {
    let disabled = match &planned.verification {
        Verification::Verified { .. } | Verification::NotClaimed { .. } => None,
        Verification::Inconclusive { reason, .. } => {
            Some(format!("could not be verified: {reason}"))
        }
        Verification::Failed { .. } => {
            Some("re-analysis found it would change the music".to_owned())
        }
    };
    #[allow(clippy::mutable_key_type)] // see `rename.rs`'s own justification for `Uri` as a key.
    let mut changes = std::collections::HashMap::new();
    for change in &planned.changes {
        // A code action edits documents that exist; a plan creating one belongs to the dialog.
        change.document?;
        let path = VfsPath::new(&change.key).ok()?;
        let uri = negotiate::vfs_path_to_uri(&path).ok()?;
        let base = lilycore::text::Text::from_str(&documents_text(ctx, &path)?).ok()?;
        let mut edits = Vec::with_capacity(change.edits.len());
        for edit in &change.edits {
            let range =
                lilycore::span::TextRange::new(edit.range.start.into(), edit.range.end.into())
                    .ok()?;
            edits.push(lsp_types::TextEdit {
                range: negotiate::text_range_to_lsp_range(&base, range, ctx.encoding)?,
                new_text: edit.text.clone(),
            });
        }
        changes.insert(uri, edits);
    }
    Some(lsp_types::CodeAction {
        title: title.to_owned(),
        kind: Some(kind),
        diagnostics: None,
        edit: disabled.is_none().then(|| lsp_types::WorkspaceEdit {
            changes: Some(changes),
            document_changes: None,
            change_annotations: None,
        }),
        command: None,
        is_preferred: Some(false),
        disabled: disabled.map(|reason| lsp_types::CodeActionDisabled { reason }),
        data: None,
    })
}

fn documents_text(ctx: &ActionContext<'_>, path: &VfsPath) -> Option<String> {
    let vfs = ctx.server.workspace.vfs();
    match vfs.existing_file_id(path) {
        Some(id) => vfs.contents(id).ok().map(|text| text.to_string()),
        None => String::from_utf8(vfs.filesystem().read(path).ok()?).ok(),
    }
}

/// The parameterless rhythm transformations, where they apply.
pub(crate) fn collect(ctx: &ActionContext<'_>) -> Vec<lsp_types::CodeAction> {
    let mut actions = Vec::new();
    let offers: [(Operation, &str, bool); 5] = [
        (
            Operation::MakeDurationsExplicit,
            "Make durations explicit",
            true,
        ),
        (
            Operation::RemoveRedundantDurations,
            "Remove redundant durations",
            true,
        ),
        (
            Operation::JoinTiedNotes,
            "Join tied notes into dotted notes",
            true,
        ),
        (
            Operation::SplitDottedNotes,
            "Split dotted notes into tied notes",
            true,
        ),
        (Operation::UnwrapTuplet, "Remove tuplet", false),
    ];
    for (operation, title, needs_selection) in offers {
        if needs_selection && ctx.range.is_empty() {
            continue;
        }
        if let Some(planned) = plan_at(ctx, &operation) {
            actions.extend(action(
                ctx,
                &planned,
                title,
                lsp_types::CodeActionKind::REFACTOR_REWRITE,
            ));
        }
    }
    actions
}
