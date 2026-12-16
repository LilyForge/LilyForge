// SPDX-License-Identifier: MIT OR Apache-2.0

//! Document synchronisation onto [`lilycore::vfs::Vfs`]'s overlay.
//!
//! `docs/ARCHITECTURE.md` §5.1: "`lilyls` receives the change, applies it to the VFS overlay, and
//! debounces... `lilycore::text` converts Monaco's UTF-16 positions to internal UTF-8 offsets.
//! This conversion happens here and nowhere else." Every method below is that step.

use lilycore::text::{Text, TextEdit, TextEdits};

use crate::negotiate;
use crate::server::{DocumentMeta, LanguageServer};

impl LanguageServer {
    /// A document was opened: its full text becomes both the VFS overlay and
    /// [`AnalysisHost`](lilyparse::db::AnalysisHost)'s tracked text for that file, and a file with
    /// no enclosing project still gets one opened for it, manifest-less, so it is never left
    /// without diagnostics just because no `lilyforge.toml` exists.
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn did_open(&mut self, params: lsp_types::DidOpenTextDocumentParams) {
        let Ok(path) = negotiate::uri_to_vfs_path(&params.text_document.uri) else {
            tracing::warn!(uri = %params.text_document.uri.as_str(), "did_open: unusable URI");
            return;
        };
        let Ok(text) = Text::from_str(&params.text_document.text) else {
            tracing::warn!(uri = %params.text_document.uri.as_str(), "did_open: invalid document text");
            return;
        };

        let file = self.workspace.vfs_mut().file_id(&path);
        self.workspace.vfs_mut().set_overlay(file, text.clone());
        self.host.set_file_text(file, text);
        self.documents.insert(
            file,
            DocumentMeta {
                version: params.text_document.version,
                edits_since_publish: 0,
            },
        );

        crate::analysis::ensure_project_for(self, &path);
    }

    /// A document changed: every content-change event is applied in order — each computed against
    /// the document state left by the previous one in the same notification, per the LSP
    /// specification — updating the VFS overlay and calling
    /// [`AnalysisHost::apply_edit`](lilyparse::db::AnalysisHost::apply_edit) for a range-based
    /// (incremental) change or
    /// [`AnalysisHost::set_file_text`](lilyparse::db::AnalysisHost::set_file_text) for a
    /// whole-document one, never a synthetic diff of the latter.
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn did_change(&mut self, params: lsp_types::DidChangeTextDocumentParams) {
        let Some(encoding) = self.position_encoding() else {
            tracing::warn!("did_change before initialize; ignored");
            return;
        };
        let Ok(path) = negotiate::uri_to_vfs_path(&params.text_document.uri) else {
            tracing::warn!(uri = %params.text_document.uri.as_str(), "did_change: unusable URI");
            return;
        };
        let Some(file) = self.workspace.vfs().existing_file_id(&path) else {
            tracing::warn!(uri = %params.text_document.uri.as_str(), "did_change: document never opened");
            return;
        };
        let Ok(mut current) = self.workspace.vfs().contents(file) else {
            return;
        };

        for change in &params.content_changes {
            match change.range {
                None => {
                    let Ok(whole) = Text::from_str(&change.text) else {
                        continue;
                    };
                    current = whole;
                    self.host.set_file_text(file, current.clone());
                }
                Some(range) => {
                    let Some(text_range) =
                        negotiate::lsp_range_to_text_range(&current, range, encoding)
                    else {
                        tracing::warn!("did_change: range outside document; skipped");
                        continue;
                    };
                    let edit = TextEdit::new(text_range, change.text.clone());
                    let Ok(edits) = TextEdits::new(vec![edit]) else {
                        continue;
                    };
                    if let Err(error) = self.host.apply_edit(file, &edits) {
                        tracing::warn!(%error, "AnalysisHost::apply_edit failed; document may be desynced");
                        continue;
                    }
                    let Ok((new_text, _offsets)) = current.apply(&edits) else {
                        continue;
                    };
                    current = new_text;
                }
            }
        }

        self.workspace.vfs_mut().set_overlay(file, current);

        if let Some(doc) = self.documents.get_mut(&file) {
            doc.version = params.text_document.version;
            doc.edits_since_publish += 1;
            if doc.edits_since_publish > 1 {
                tracing::debug!(
                    ?file,
                    collapsed = doc.edits_since_publish,
                    debounce = ?self.config.debounce,
                    "debounce collapsing a burst of edits before the next publish",
                );
            }
        }

        crate::analysis::on_document_changed(self, &path);
        crate::diagnostics::invalidate_build_diagnostics(self, file);
        self.semantic_tokens_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&file);
    }

    /// A document was closed: its overlay is removed (so `Vfs::contents` falls back to disk), and
    /// it stops being "open" — every per-document query in this crate returns `None` for a file
    /// that is not open, per each method's own contract.
    #[allow(clippy::needless_pass_by_value)] // matches this module's API and the LSP dispatch idiom — see `server::initialize`'s own comment.
    pub fn did_close(&mut self, params: lsp_types::DidCloseTextDocumentParams) {
        let Ok(path) = negotiate::uri_to_vfs_path(&params.text_document.uri) else {
            return;
        };
        let Some(file) = self.workspace.vfs().existing_file_id(&path) else {
            return;
        };
        self.workspace.vfs_mut().remove_overlay(file);
        self.documents.remove(&file);
        self.semantic_tokens_cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&file);
    }
}
