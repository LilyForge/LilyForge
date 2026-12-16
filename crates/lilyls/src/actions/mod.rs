// SPDX-License-Identifier: MIT OR Apache-2.0

//! Code actions and refactoring.
//!
//! Every action here computes its [`lsp_types::WorkspaceEdit`] eagerly, at `code_action` time —
//! there is nothing left for [`LanguageServer::resolve_code_action`] to add, so it is the identity
//! function. LSP allows this: `resolve` support exists for servers whose actions are expensive to
//! compute up front, which none of these are (every one of them is a bounded,
//! single-file-or-compilation-unit CST/`Index` query).

pub(crate) mod convert;
pub(crate) mod extract;
pub(crate) mod help;
pub(crate) mod override_move;
pub(crate) mod quickfix;
pub(crate) mod relabs;
pub(crate) mod transform;

use lilycore::cancel::CancellationToken;
use lilycore::id::FileId;
use lilycore::span::TextRange;
use lilycore::text::PositionEncoding;
use lilycore::vfs::VfsPath;

use crate::negotiate;
use crate::server::LanguageServer;

pub use convert::COMMAND as CONVERT_LY_COMMAND;

/// Everything every action-collecting function needs, bundled so each one takes one argument
/// instead of six.
pub(crate) struct ActionContext<'a> {
    pub(crate) server: &'a LanguageServer,
    pub(crate) file: FileId,
    pub(crate) path: &'a VfsPath,
    pub(crate) uri: &'a lsp_types::Uri,
    pub(crate) range: TextRange,
    pub(crate) encoding: PositionEncoding,
    pub(crate) token: &'a CancellationToken,
}

impl LanguageServer {
    /// `None` for a document that is not open or an already-cancelled `token`. An open document
    /// with nothing actionable in `params.range` answers `Some(vec![])`.
    #[must_use]
    #[allow(clippy::needless_pass_by_value)]
    pub fn code_action(
        &self,
        params: lsp_types::CodeActionParams,
        token: &CancellationToken,
    ) -> Option<lsp_types::CodeActionResponse> {
        let encoding = self.position_encoding()?;
        let path = negotiate::uri_to_vfs_path(&params.text_document.uri).ok()?;
        let file = self.workspace.vfs().existing_file_id(&path)?;
        if !self.documents.contains_key(&file) {
            return None;
        }
        token.check().ok()?;

        let text = self.workspace.vfs().contents(file).ok()?;
        let range = negotiate::lsp_range_to_text_range(&text, params.range, encoding)?;

        let ctx = ActionContext {
            server: self,
            file,
            path: &path,
            uri: &params.text_document.uri,
            range,
            encoding,
            token,
        };

        let mut actions = Vec::new();
        actions.extend(quickfix::collect(&ctx));
        actions.extend(help::collect(&ctx));
        actions.extend(convert::collect(&ctx));
        actions.extend(relabs::collect(&ctx));
        actions.extend(extract::collect(&ctx));
        actions.extend(override_move::collect(&ctx));
        actions.extend(transform::collect(&ctx));

        Some(
            actions
                .into_iter()
                .map(lsp_types::CodeActionOrCommand::CodeAction)
                .collect(),
        )
    }

    /// The identity function — see this module's own documentation for why.
    #[must_use]
    pub fn resolve_code_action(&self, action: lsp_types::CodeAction) -> lsp_types::CodeAction {
        action
    }
}

/// One file's worth of edits, wrapped as a single-file [`lsp_types::WorkspaceEdit`] — the shape
/// every action in this module that touches only the document it was invoked on needs.
pub(crate) fn single_file_edit(
    uri: &lsp_types::Uri,
    edits: Vec<lsp_types::TextEdit>,
) -> lsp_types::WorkspaceEdit {
    #[allow(clippy::mutable_key_type)] // see `rename.rs`'s own justification for `Uri` as a key.
    let mut changes = std::collections::HashMap::new();
    changes.insert(uri.clone(), edits);
    lsp_types::WorkspaceEdit {
        changes: Some(changes),
        document_changes: None,
        change_annotations: None,
    }
}
