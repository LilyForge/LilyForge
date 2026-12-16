// SPDX-License-Identifier: GPL-3.0-or-later

//! The `ls` dispatcher domain: a thin, verified translation from LSP-shaped JSON to
//! [`lilyls::LanguageServer`]'s own typed methods.
//!
//! # This is a translation, not a reimplementation
//!
//! Every handler below does exactly one of two things:
//!
//! - **Deserialise, call, serialise** (`register_thin`/`register_thin_no_token`): the params
//!   deserialise into `lsp_types`' own request type, the matching `LanguageServer` method is called
//!   with them, and the result serialises straight back out. No handler filters a result, reorders
//!   it, or decides what to show — that would be domain logic leaking into the application, which
//!   `cargo xtask check-ls-handlers` (a CI job) exists to catch by construction: both macros define
//!   the *only* shape a `ls/*` handler can take, so a handler that needed to do more than this
//!   could not be written with them.
//! - **Lifecycle and document sync** ([`lifecycle`], [`sync`]): `initialize` negotiates a
//!   position encoding and is not a bare `Option`-returning call, and `did_open`/`did_change` are
//!   the one place `docs/POSITION-ENCODING.md`'s debounce policy value (`ServerConfig::debounce`)
//!   has to be turned into an actual timer — `lilyls`'s own module doc names this as deliberately
//!   the transport's job, not the library's, since the library has no executor of its own. That
//!   timer, and the `ls/textDocument/publishDiagnostics` event it eventually publishes, is the one
//!   piece of this module that is more than pure translation, and it is confined to [`sync`] alone.
//!
//! # File layout, and why it differs from a strict one-file-per-`lilyls`-module split
//!
//! One file per `lilyls` source module would be the obvious layout. Once every thin handler
//! collapses to the single macro invocation below, that split would mean a dozen-plus files each
//! containing one line — worse for auditing "is this handler thin" than the macros themselves
//! already are, since the macros are what actually make a violation impossible to write, not the
//! file boundary. The thin handlers are grouped here, by capability, in one file; [`lifecycle`] and
//! [`sync`] — the two places with real logic — get their own files, which is where a file boundary
//! actually earns its keep.
//!
//! # Cancellation (D3)
//!
//! `lilycore::cancel::CancellationToken`, `lilyls`'s own cancellation type, is threaded through
//! every method that accepts one — `register_thin` passes the dispatcher's own per-request token
//! straight in, so `crates/lilybridge/src/dispatch.rs`'s existing
//! `CancelRequest`/`Dispatcher::cancel` path is the only cancellation mechanism here, never a
//! second one. Seven methods — `resolve_code_action`, `prepare_rename`, `folding_range`,
//! `selection_range`, `document_link`, `inlay_hint`, `signature_help` — take no token at all and
//! (where they need one internally) build their own (`LanguageServer`'s own choice,
//! `crates/lilyls/src/*.rs`); `register_thin_no_token` is used for those. Cancellation still works
//! for them at the dispatcher layer — `Dispatcher::dispatch` races *every* handler future against
//! the request's token regardless of what the handler's body does with it — it just cannot
//! interrupt `LanguageServer`'s own computation partway through.
//!
//! # What is deliberately not wired here
//!
//! [`lilyls::LanguageServer::record_build_outcome`] feeds "merged diagnostics, static plus retained
//! build", but no `ls/*` method records a `lilybuild::BuildOutcome`: in the IDE, the language
//! server's merge sees static diagnostics only, and a build's diagnostics travel through
//! `lilybridge`'s `build` domain instead.

mod lifecycle;
mod sync;

use std::sync::Arc;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::BridgeError;
use lilycore::vfs::Vfs;
use lilyls::{LanguageServer, ServerConfig};
use tokio::sync::Mutex;

pub(crate) use sync::LsState;

/// One `LanguageServer` instance for the application's one open workspace (constructed once, not
/// per request), plus the state [`sync`]'s debounced diagnostics publishing needs.
pub(crate) fn new_ls_state(vfs: Vfs, config: ServerConfig, events: Arc<EventBus>) -> Arc<LsState> {
    let debounce = config.debounce;
    let server = LanguageServer::new(vfs, config);
    Arc::new(LsState::new(Mutex::new(server), events, debounce))
}

/// Deserialise, call, serialise — nothing else. `$method` takes `(params, &CancellationToken)`;
/// the token is the dispatcher's own per-request one (D3).
macro_rules! register_thin {
    ($dispatcher:expr, $state:expr, $lsp_method:literal, $method:ident, $params_ty:ty) => {{
        let state = std::sync::Arc::clone($state);
        $dispatcher.register($lsp_method, move |params, token| {
            let state = std::sync::Arc::clone(&state);
            async move {
                let params: $params_ty = serde_json::from_value(params).map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
                let result = state.server.lock().await.$method(params, &token);
                serde_json::to_value(&result).map_err(|error| {
                    BridgeError::internal(format!("cannot encode a response: {error}"))
                })
            }
        });
    }};
}

/// As `register_thin`, for the six `LanguageServer` methods that take no `CancellationToken`
/// parameter at all (D3) — cancellation still works at the dispatcher layer, just not inside the
/// method's own computation.
macro_rules! register_thin_no_token {
    ($dispatcher:expr, $state:expr, $lsp_method:literal, $method:ident, $params_ty:ty) => {{
        let state = std::sync::Arc::clone($state);
        $dispatcher.register($lsp_method, move |params, _token| {
            let state = std::sync::Arc::clone(&state);
            async move {
                let params: $params_ty = serde_json::from_value(params).map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
                let result = state.server.lock().await.$method(params);
                serde_json::to_value(&result).map_err(|error| {
                    BridgeError::internal(format!("cannot encode a response: {error}"))
                })
            }
        });
    }};
}

/// Register every `ls/*` handler on `dispatcher`.
///
/// Long by line count, not by complexity: every line past `lifecycle`/`sync` is one call to
/// `register_thin`/`register_thin_no_token`, mechanically identical to every other, per this
/// module's own doc — `clippy::too_many_lines` is measuring a flat list, not nested logic.
#[allow(
    clippy::too_many_lines,
    reason = "a flat, mechanically uniform list of macro calls, one per method — see the doc \
              comment above"
)]
pub(crate) fn register_ls_handlers(dispatcher: &mut Dispatcher, state: &Arc<LsState>) {
    lifecycle::register(dispatcher, state);
    sync::register(dispatcher, state);
    register_reset_workspace(dispatcher, state);

    // Diagnostics: `ls/textDocument/diagnostic` is deliberately not registered as a pull request
    // — `LanguageServer::diagnostics` is not shaped like one (`uri` and a token, not an
    // `lsp_types::DocumentDiagnosticParams`), and `sync`'s debounced push already satisfies the design.

    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/completion",
        completion,
        lsp_types::CompletionParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/hover",
        hover,
        lsp_types::HoverParams
    );

    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/definition",
        goto_definition,
        lsp_types::GotoDefinitionParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/references",
        references,
        lsp_types::ReferenceParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/documentSymbol",
        document_symbols,
        lsp_types::DocumentSymbolParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/workspace/symbol",
        workspace_symbols,
        lsp_types::WorkspaceSymbolParams
    );
    // `ls/workspace-search`: not part of the LSP
    // specification, so its params/result are `lilyls::search`'s own types, not `lsp_types`' —
    // still a thin translation via `register_thin!`, matching `ls/reset-workspace`'s own reasoning
    // for why this domain's non-spec methods still belong here rather than a bespoke `lilybridge`
    // DTO set (`docs/BRIDGE-PROTOCOL.md` §3's "The `ls` domain" section).
    register_thin!(
        dispatcher,
        state,
        "ls/workspace-search",
        workspace_search,
        lilyls::WorkspaceSearchParams
    );

    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/semanticTokens/full",
        semantic_tokens_full,
        lsp_types::SemanticTokensParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/semanticTokens/full/delta",
        semantic_tokens_delta,
        lsp_types::SemanticTokensDeltaParams
    );

    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/formatting",
        formatting,
        lsp_types::DocumentFormattingParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/rangeFormatting",
        range_formatting,
        lsp_types::DocumentRangeFormattingParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/onTypeFormatting",
        on_type_formatting,
        lsp_types::DocumentOnTypeFormattingParams
    );

    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/codeAction",
        code_action,
        lsp_types::CodeActionParams
    );
    register_thin_no_token!(
        dispatcher,
        state,
        "ls/codeAction/resolve",
        resolve_code_action,
        lsp_types::CodeAction
    );

    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/prepareRename",
        prepare_rename,
        lsp_types::TextDocumentPositionParams
    );
    register_thin!(
        dispatcher,
        state,
        "ls/textDocument/rename",
        rename,
        lsp_types::RenameParams
    );

    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/foldingRange",
        folding_range,
        lsp_types::FoldingRangeParams
    );
    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/selectionRange",
        selection_range,
        lsp_types::SelectionRangeParams
    );

    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/documentLink",
        document_link,
        lsp_types::DocumentLinkParams
    );
    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/inlayHint",
        inlay_hint,
        lsp_types::InlayHintParams
    );
    register_thin_no_token!(
        dispatcher,
        state,
        "ls/textDocument/signatureHelp",
        signature_help,
        lsp_types::SignatureHelpParams
    );
}

/// `params.root`: this crate's own, minimal params shape for `ls/reset-workspace`, rather than a
/// `lilybridge::dto::project` type — `apps/lilyforge/src-tauri` may depend on `lilybridge` and
/// `lilyls` only, never re-import one crate's DTO as if it were the other's request type; the one
/// field this method actually needs is trivially its own.
#[derive(Debug, serde::Deserialize)]
struct ResetWorkspaceParams {
    root: String,
}

/// `ls/reset-workspace`: the one `ls` method this crate defines that has no matching
/// `lilyls`/LSP-specification request — this application's own bridge between the project-opening
/// lifecycle (`lilybridge`'s `project/open`/`project/close`) and `LanguageServer`'s "one instance
/// per open workspace" contract. Still a thin translation, not a reimplementation (see
/// [`LsState::reinitialize_workspace`]'s own doc for why a full swap, rather than a second
/// `initialize`, is the correct translation here).
fn register_reset_workspace(dispatcher: &mut Dispatcher, state: &Arc<LsState>) {
    let reset_state = Arc::clone(state);
    dispatcher.register("ls/reset-workspace", move |params, _token| {
        let state = Arc::clone(&reset_state);
        async move {
            let params: ResetWorkspaceParams = serde_json::from_value(params).map_err(|error| {
                BridgeError::invalid_request(format!("malformed params: {error}"))
            })?;
            let root = lilycore::vfs::VfsPath::new(&params.root).map_err(|error| {
                BridgeError::invalid_request(format!("bad path {:?}: {error}", params.root))
            })?;
            let result = state
                .reinitialize_workspace(&root)
                .await
                .map_err(|error| BridgeError::invalid_request(error.to_string()))?;
            serde_json::to_value(&result).map_err(|error| {
                BridgeError::internal(format!("cannot encode a response: {error}"))
            })
        }
    });
}
