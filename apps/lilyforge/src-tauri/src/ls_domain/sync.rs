// SPDX-License-Identifier: GPL-3.0-or-later

//! `ls/textDocument/didOpen`, `didChange`, `didClose` — document sync, plus the one piece of real
//! logic anywhere in the `ls` domain: turning `ServerConfig::debounce`'s policy value into an
//! actual timer that eventually publishes `ls/textDocument/publishDiagnostics` (see the parent
//! module's own doc, "Lifecycle and document sync").

use std::collections::HashMap;
use std::str::FromStr as _;
use std::sync::Arc;
use std::time::Duration;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::BridgeError;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyls::{LanguageServer, ServerConfig, ServerError};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// The `ls` domain's shared state: one `LanguageServer` (constructed once, not per request), the
/// event bus [`publish_diagnostics`] publishes to, the debounce policy value the `LanguageServer`
/// was constructed with, and one pending debounce timer per currently-open document.
pub(crate) struct LsState {
    pub(super) server: Mutex<LanguageServer>,
    events: Arc<EventBus>,
    debounce: Duration,
    /// Keyed by the document's URI as a string — `lsp_types::Uri` does not implement `Hash`.
    /// Aborted and replaced on every `did_open`/`did_change` for the same document; aborted and
    /// removed on `did_close`, since a closed document has nothing left to debounce a publish for.
    pending_diagnostics: Mutex<HashMap<String, JoinHandle<()>>>,
}

impl LsState {
    pub(super) fn new(
        server: Mutex<LanguageServer>,
        events: Arc<EventBus>,
        debounce: Duration,
    ) -> Self {
        Self {
            server,
            events,
            debounce,
            pending_diagnostics: Mutex::new(HashMap::new()),
        }
    }

    /// Rebind this session's one [`LanguageServer`] (one instance per open workspace) to `root`:
    /// the project-opening lifecycle needs a way to point the language server at a *different*
    /// workspace after start-up, which `ls/initialize` alone cannot do —
    /// [`LanguageServer::initialize`] refuses a second call ([`ServerError::AlreadyInitialized`]),
    /// and [`LanguageServer::shutdown`] leaves the session in `ShuttingDown`, not `Uninitialized`,
    /// so it cannot be reused to "reset and re-initialize" either (`crates/lilyls/src/server.rs`'s
    /// own `Lifecycle` doc). The one documented way back to `Uninitialized` is a fresh
    /// [`LanguageServer::new`], so that is what this does — a full swap, not a reimplementation of
    /// anything `initialize` already does: the negotiation, capability advertisement and
    /// workspace-folder opening below are the exact same [`LanguageServer::initialize`] call
    /// `ls/initialize` itself makes (`lifecycle::register`), just invoked here instead of over the
    /// dispatcher a second time.
    ///
    /// Every debounced-diagnostics timer for the *previous* workspace's documents is aborted first,
    /// so stale diagnostics are cleared rather than published: a timer that outlived the swap would
    /// eventually call `diagnostics` against a `LanguageServer` that no longer has the document it
    /// was scheduled for.
    ///
    /// # Errors
    ///
    /// [`ServerError::InvalidUri`] if `root` cannot be expressed as a document URI (not expected
    /// in practice: [`VfsPath`] is always absolute).
    pub(crate) async fn reinitialize_workspace(
        &self,
        root: &VfsPath,
    ) -> Result<lsp_types::InitializeResult, ServerError> {
        {
            let mut pending = self.pending_diagnostics.lock().await;
            for (_uri, handle) in pending.drain() {
                handle.abort();
            }
        }

        let vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let mut server = self.server.lock().await;
        *server = LanguageServer::new(
            vfs,
            ServerConfig {
                debounce: self.debounce,
            },
        );

        let uri = lsp_types::Uri::from_str(&root.to_uri())
            .map_err(|_error| ServerError::InvalidUri(root.as_str().to_owned()))?;
        let params = lsp_types::InitializeParams {
            workspace_folders: Some(vec![lsp_types::WorkspaceFolder {
                uri,
                name: root.as_str().to_owned(),
            }]),
            ..lsp_types::InitializeParams::default()
        };
        let result = server.initialize(params)?;
        server.initialized();
        Ok(result)
    }
}

pub(super) fn register(dispatcher: &mut Dispatcher, state: &Arc<LsState>) {
    let did_open_state = Arc::clone(state);
    dispatcher.register("ls/textDocument/didOpen", move |params, _token| {
        let state = Arc::clone(&did_open_state);
        async move {
            let params: lsp_types::DidOpenTextDocumentParams = serde_json::from_value(params)
                .map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
            let uri = params.text_document.uri.clone();
            state.server.lock().await.did_open(params);
            schedule_diagnostics(&state, uri).await;
            Ok(serde_json::json!({}))
        }
    });

    let did_change_state = Arc::clone(state);
    dispatcher.register("ls/textDocument/didChange", move |params, _token| {
        let state = Arc::clone(&did_change_state);
        async move {
            let params: lsp_types::DidChangeTextDocumentParams = serde_json::from_value(params)
                .map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
            let uri = params.text_document.uri.clone();
            state.server.lock().await.did_change(params);
            schedule_diagnostics(&state, uri).await;
            Ok(serde_json::json!({}))
        }
    });

    let did_close_state = Arc::clone(state);
    dispatcher.register("ls/textDocument/didClose", move |params, _token| {
        let state = Arc::clone(&did_close_state);
        async move {
            let params: lsp_types::DidCloseTextDocumentParams = serde_json::from_value(params)
                .map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
            let uri = params.text_document.uri.clone();
            state.server.lock().await.did_close(params);
            cancel_pending_diagnostics(&state, &uri).await;
            Ok(serde_json::json!({}))
        }
    });
}

/// (Re)start `uri`'s debounce timer: any previous, still-pending one is aborted first, matching
/// `ServerConfig::debounce`'s own contract — "a burst of edits collapses into one publish", not
/// one publish per edit.
async fn schedule_diagnostics(state: &Arc<LsState>, uri: lsp_types::Uri) {
    let key = uri.as_str().to_owned();
    let mut pending = state.pending_diagnostics.lock().await;
    if let Some(previous) = pending.remove(&key) {
        previous.abort();
    }
    let debounce = state.debounce;
    let task_state = Arc::clone(state);
    let handle = tokio::spawn(async move {
        tokio::time::sleep(debounce).await;
        publish_diagnostics(&task_state, &uri).await;
    });
    pending.insert(key, handle);
}

/// Cancel `uri`'s pending debounce timer, if it has one — `did_close`'s own call: a closed
/// document has nothing left to publish diagnostics for.
async fn cancel_pending_diagnostics(state: &Arc<LsState>, uri: &lsp_types::Uri) {
    let mut pending = state.pending_diagnostics.lock().await;
    if let Some(handle) = pending.remove(uri.as_str()) {
        handle.abort();
    }
}

/// Compute `uri`'s current diagnostics and publish them on `ls/textDocument/publishDiagnostics`, in
/// the same shape (`lsp_types::PublishDiagnosticsParams`) a real LSP server would notify with — no
/// LilyForge-specific diagnostics DTO is invented for this.
async fn publish_diagnostics(state: &Arc<LsState>, uri: &lsp_types::Uri) {
    let token = CancellationToken::new();
    let diagnostics = {
        let server = state.server.lock().await;
        server.diagnostics(uri, &token).unwrap_or_default()
    };
    state.events.publish(
        "ls/textDocument/publishDiagnostics",
        lsp_types::PublishDiagnosticsParams {
            uri: uri.clone(),
            diagnostics,
            version: None,
        },
    );
}
