// SPDX-License-Identifier: GPL-3.0-or-later

//! The LSP method → [`LanguageServer`] wiring, over `lsp-server`'s synchronous, thread-and-channel
//! transport (`docs/DEPENDENCIES.md` §3.20).
//!
//! # Shape
//!
//! - **The main thread** owns the connection's channels, negotiates `initialize`, applies every
//!   document-sync **notification** (`didOpen`/`didChange`/`didClose`) directly (never through the
//!   worker pool — sync must stay strictly ordered), publishes diagnostics after each one, and
//!   tracks in-flight requests for `$/cancelRequest`.
//! - **The worker pool** — [`worker_count`] threads, bounded, reading from one unbounded task
//!   queue — services every LSP **request** (every one of them is a `&self` query method on
//!   [`LanguageServer`]; only notifications ever need `&mut self`). The queue is deliberately
//!   unbounded, not the thread count: a bounded queue would make the *main* thread's own
//!   `sender.send` block under load, which is exactly the "a slow completion blocks diagnostics"
//!   failure this design exists to avoid — the main thread must stay free to keep reading
//!   `connection.receiver` so notifications and cancellations are never queued behind a slow
//!   request.
//! - **`Arc<RwLock<LanguageServer>>`**, not a single global `Mutex`: `LanguageServer: Send + Sync`
//!   (asserted directly in `lilyls`'s own test suite) lets every worker take a **read** lock to
//!   run a query concurrently with every other in-flight query and with the main thread's own
//!   diagnostics-publishing reads; only a document-sync notification takes the brief **write**
//!   lock a mutation needs.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use crossbeam_channel::{Receiver, Sender};
use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs};
use lilyls::{LanguageServer, ServerConfig};
use lsp_server::{
    Connection, ErrorCode, Message, Notification as RawNotification, Request as RawRequest,
    RequestId, Response,
};
use lsp_types::notification::Notification as _;
use lsp_types::request::Request as _;

/// How many requests may be serviced concurrently — the available parallelism, floored at `1`,
/// the same default `lilybuild::scheduler::SchedulerOptions::default` uses for its own bounded
/// concurrency, for consistency across the two schedulers in this workspace.
fn worker_count() -> usize {
    std::thread::available_parallelism()
        .map(std::num::NonZeroUsize::get)
        .unwrap_or(1)
}

/// One unit of work for the pool: a request to answer, and the token that answers it if
/// `$/cancelRequest` names it first.
struct Task {
    request: RawRequest,
    token: CancellationToken,
}

type Shared = Arc<RwLock<LanguageServer>>;
type CancelMap = Arc<Mutex<HashMap<RequestId, CancellationToken>>>;

/// Runs the server to completion: the `initialize` handshake, the worker pool, the main dispatch
/// loop, and a clean shutdown on `shutdown`/`exit` or on stdin closing (a closed stdin ends the
/// `for` loop below exactly as `exit` would, since `Connection::stdio`'s reader thread exits and
/// drops the channel).
///
/// # Errors
///
/// A [`lsp_server::ProtocolError`] if the handshake or the transport itself fails.
pub(crate) fn run() -> anyhow::Result<()> {
    let (connection, io_threads) = Connection::stdio();

    let (request_id, params) = connection.initialize_start()?;
    let init_params: lsp_types::InitializeParams = serde_json::from_value(params)?;

    let vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    let init_result = match server.initialize(init_params) {
        Ok(result) => result,
        Err(error) => {
            connection.sender.send(Message::Response(Response::new_err(
                request_id,
                ErrorCode::InternalError as i32,
                error.to_string(),
            )))?;
            // `connection.sender` must be dropped before `io_threads.join()` — see the note
            // below, on the same field, for why.
            drop(connection);
            io_threads.join()?;
            return Ok(());
        }
    };
    connection.initialize_finish(request_id, serde_json::to_value(init_result)?)?;
    server.initialized();

    let shared: Shared = Arc::new(RwLock::new(server));
    let cancel_map: CancelMap = Arc::new(Mutex::new(HashMap::new()));

    // Cloned out of `connection` up front so that every long-lived user of it (the worker pool,
    // diagnostics publishing) holds this clone, never `connection.sender` itself — `connection`
    // is dropped in full before `io_threads.join()` below, and `lsp_server`'s writer thread only
    // exits once *every* clone of the sender it was built from is gone. Leaving `connection`
    // alive past that point (its own `sender` field counts as one such clone) is exactly what
    // would make `io_threads.join()` hang forever after a client that closes stdin right after
    // `exit`, instead of returning promptly.
    let sender = connection.sender.clone();

    let (task_sender, task_receiver) = crossbeam_channel::unbounded::<Task>();
    let workers = spawn_workers(
        worker_count(),
        &task_receiver,
        &shared,
        &sender,
        &cancel_map,
    );

    for message in &connection.receiver {
        match message {
            Message::Request(request) => {
                if connection.handle_shutdown(&request)? {
                    break;
                }
                let token = CancellationToken::new();
                cancel_map
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(request.id.clone(), token.clone());
                let _ = task_sender.send(Task { request, token });
            }
            Message::Notification(notification) => {
                if notification.method == lsp_types::notification::Exit::METHOD {
                    break;
                }
                handle_notification(notification, &shared, &sender, &cancel_map);
            }
            Message::Response(_) => {
                // This binary never sends a server-initiated request, so no response to one is
                // ever expected; a client that sends one anyway is ignored, not an error.
            }
        }
    }

    drop(task_sender);
    for worker in workers {
        let _ = worker.join();
    }
    drop(sender);
    drop(connection);
    io_threads.join()?;
    Ok(())
}

fn spawn_workers(
    count: usize,
    receiver: &Receiver<Task>,
    server: &Shared,
    sender: &Sender<Message>,
    cancel_map: &CancelMap,
) -> Vec<std::thread::JoinHandle<()>> {
    (0..count)
        .map(|_| {
            let receiver = receiver.clone();
            let server = Arc::clone(server);
            let sender = sender.clone();
            let cancel_map = Arc::clone(cancel_map);
            std::thread::spawn(move || {
                while let Ok(task) = receiver.recv() {
                    let id = task.request.id.clone();
                    let response = handle_request(task.request, &task.token, &server);
                    cancel_map
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .remove(&id);
                    let _ = sender.send(Message::Response(response));
                }
            })
        })
        .collect()
}

fn handle_notification(
    notification: RawNotification,
    server: &Shared,
    sender: &Sender<Message>,
    cancel_map: &CancelMap,
) {
    use lsp_types::notification::{
        Cancel, DidChangeTextDocument, DidCloseTextDocument, DidOpenTextDocument, Initialized,
    };

    match notification.method.as_str() {
        Initialized::METHOD => {}
        Cancel::METHOD => {
            if let Ok(params) = notification.extract::<lsp_types::CancelParams>(Cancel::METHOD) {
                let id = match params.id {
                    lsp_types::NumberOrString::Number(n) => RequestId::from(n),
                    lsp_types::NumberOrString::String(s) => RequestId::from(s),
                };
                if let Some(token) = cancel_map
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .get(&id)
                {
                    token.cancel();
                }
            }
        }
        DidOpenTextDocument::METHOD => {
            if let Ok(params) = notification
                .extract::<lsp_types::DidOpenTextDocumentParams>(DidOpenTextDocument::METHOD)
            {
                let uri = params.text_document.uri.clone();
                server
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .did_open(params);
                publish_diagnostics(&uri, server, sender);
            }
        }
        DidChangeTextDocument::METHOD => {
            if let Ok(params) = notification
                .extract::<lsp_types::DidChangeTextDocumentParams>(DidChangeTextDocument::METHOD)
            {
                let uri = params.text_document.uri.clone();
                server
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .did_change(params);
                publish_diagnostics(&uri, server, sender);
            }
        }
        DidCloseTextDocument::METHOD => {
            if let Ok(params) = notification
                .extract::<lsp_types::DidCloseTextDocumentParams>(DidCloseTextDocument::METHOD)
            {
                server
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .did_close(params);
            }
        }
        other => {
            tracing::debug!(method = other, "unhandled notification");
        }
    }
}

fn publish_diagnostics(uri: &lsp_types::Uri, server: &Shared, sender: &Sender<Message>) {
    let token = CancellationToken::new();
    let diagnostics = {
        let guard = server
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.diagnostics(uri, &token)
    };
    let Some(diagnostics) = diagnostics else {
        return;
    };
    let params = lsp_types::PublishDiagnosticsParams {
        uri: uri.clone(),
        diagnostics,
        version: None,
    };
    let notification = RawNotification::new(
        lsp_types::notification::PublishDiagnostics::METHOD.to_owned(),
        params,
    );
    let _ = sender.send(Message::Notification(notification));
}

/// Extracts `R::Params` from `request` (whose method is already known to match `R::METHOD`) and
/// returns the `(id, params)` pair, or a `ParseError` response if the client sent malformed params
/// — never a panic: a malformed request is answered, never fatal.
fn extract<R: lsp_types::request::Request>(
    request: RawRequest,
) -> Result<(RequestId, R::Params), Response> {
    // Captured before `extract` consumes `request`: `ExtractError::JsonError` (a malformed
    // params object) discards the original request entirely, and a `ParseError` response is
    // useless to the client if it cannot be correlated back to the request that caused it.
    let id = request.id.clone();
    request
        .extract::<R::Params>(R::METHOD)
        .map_err(|error| match error {
            lsp_server::ExtractError::MethodMismatch(request) => Response::new_err(
                request.id,
                ErrorCode::InternalError as i32,
                "method mismatch during dispatch".to_owned(),
            ),
            lsp_server::ExtractError::JsonError { method, error } => Response::new_err(
                id,
                ErrorCode::ParseError as i32,
                format!("{method}: {error}"),
            ),
        })
}

macro_rules! query {
    ($request:expr, $server:expr, $token:expr, $method:ident, $Req:ty) => {{
        match extract::<$Req>($request) {
            Ok((id, params)) => {
                let guard = $server
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let result = guard.$method(params, $token);
                Response::new_ok(id, result)
            }
            Err(response) => response,
        }
    }};
}

macro_rules! query_no_token {
    ($request:expr, $server:expr, $method:ident, $Req:ty) => {{
        match extract::<$Req>($request) {
            Ok((id, params)) => {
                let guard = $server
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let result = guard.$method(params);
                Response::new_ok(id, result)
            }
            Err(response) => response,
        }
    }};
}

#[allow(clippy::too_many_lines)]
fn handle_request(request: RawRequest, token: &CancellationToken, server: &Shared) -> Response {
    use lsp_types::request::{
        CodeActionRequest, CodeActionResolveRequest, Completion, DocumentLinkRequest,
        DocumentSymbolRequest, ExecuteCommand, FoldingRangeRequest, Formatting, GotoDefinition,
        HoverRequest, InlayHintRequest, OnTypeFormatting, PrepareRenameRequest, RangeFormatting,
        References, Rename, SelectionRangeRequest, SemanticTokensFullDeltaRequest,
        SemanticTokensFullRequest, SignatureHelpRequest, WorkspaceSymbolRequest,
    };

    match request.method.as_str() {
        HoverRequest::METHOD => query!(request, server, token, hover, HoverRequest),
        Completion::METHOD => query!(request, server, token, completion, Completion),
        GotoDefinition::METHOD => query!(request, server, token, goto_definition, GotoDefinition),
        References::METHOD => query!(request, server, token, references, References),
        DocumentSymbolRequest::METHOD => {
            query!(
                request,
                server,
                token,
                document_symbols,
                DocumentSymbolRequest
            )
        }
        WorkspaceSymbolRequest::METHOD => {
            query!(
                request,
                server,
                token,
                workspace_symbols,
                WorkspaceSymbolRequest
            )
        }
        SemanticTokensFullRequest::METHOD => {
            query!(
                request,
                server,
                token,
                semantic_tokens_full,
                SemanticTokensFullRequest
            )
        }
        SemanticTokensFullDeltaRequest::METHOD => query!(
            request,
            server,
            token,
            semantic_tokens_delta,
            SemanticTokensFullDeltaRequest
        ),
        Formatting::METHOD => query!(request, server, token, formatting, Formatting),
        RangeFormatting::METHOD => {
            query!(request, server, token, range_formatting, RangeFormatting)
        }
        OnTypeFormatting::METHOD => {
            query!(request, server, token, on_type_formatting, OnTypeFormatting)
        }
        CodeActionRequest::METHOD => {
            query!(request, server, token, code_action, CodeActionRequest)
        }
        Rename::METHOD => query!(request, server, token, rename, Rename),
        FoldingRangeRequest::METHOD => {
            query_no_token!(request, server, folding_range, FoldingRangeRequest)
        }
        SelectionRangeRequest::METHOD => {
            query_no_token!(request, server, selection_range, SelectionRangeRequest)
        }
        DocumentLinkRequest::METHOD => {
            query_no_token!(request, server, document_link, DocumentLinkRequest)
        }
        InlayHintRequest::METHOD => {
            query_no_token!(request, server, inlay_hint, InlayHintRequest)
        }
        SignatureHelpRequest::METHOD => {
            query_no_token!(request, server, signature_help, SignatureHelpRequest)
        }
        PrepareRenameRequest::METHOD => {
            query_no_token!(request, server, prepare_rename, PrepareRenameRequest)
        }
        CodeActionResolveRequest::METHOD => match extract::<CodeActionResolveRequest>(request) {
            Ok((id, action)) => {
                let guard = server
                    .read()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                Response::new_ok(id, guard.resolve_code_action(action))
            }
            Err(response) => response,
        },
        ExecuteCommand::METHOD => match extract::<ExecuteCommand>(request) {
            Ok((id, params)) => execute_command(id, &params),
            Err(response) => response,
        },
        "lilyforge/buildStatus" => {
            match extract_custom::<lilyls::BuildStatusParams>(request, "lilyforge/buildStatus") {
                Ok((id, params)) => {
                    let guard = server
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    Response::new_ok(id, guard.build_status(params))
                }
                Err(response) => response,
            }
        }
        "lilyforge/pointAndClick" => {
            match extract_custom::<lilyls::PointAndClickParams>(request, "lilyforge/pointAndClick")
            {
                Ok((id, params)) => {
                    let guard = server
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    Response::new_ok(id, guard.point_and_click(params))
                }
                Err(response) => response,
            }
        }
        "lilyforge/grob/query" => {
            match extract_custom::<lilyls::GrobQueryParams>(request, "lilyforge/grob/query") {
                Ok((id, params)) => {
                    let guard = server
                        .read()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    Response::new_ok(id, guard.grob_query(params))
                }
                Err(response) => response,
            }
        }
        other => Response::new_err(
            request.id,
            ErrorCode::MethodNotFound as i32,
            format!("unknown method: {other}"),
        ),
    }
}

/// [`extract`]'s counterpart for `lilyforge/*` custom requests, which have no
/// [`lsp_types::request::Request`] impl of their own (they are not part of standard LSP).
fn extract_custom<P: serde::de::DeserializeOwned>(
    request: RawRequest,
    method: &str,
) -> Result<(RequestId, P), Response> {
    // See `extract`'s own comment on why `id` is captured before the request is consumed.
    let id = request.id.clone();
    request.extract::<P>(method).map_err(|error| match error {
        lsp_server::ExtractError::MethodMismatch(request) => Response::new_err(
            request.id,
            ErrorCode::InternalError as i32,
            "method mismatch during dispatch".to_owned(),
        ),
        lsp_server::ExtractError::JsonError { method, error } => Response::new_err(
            id,
            ErrorCode::ParseError as i32,
            format!("{method}: {error}"),
        ),
    })
}

fn execute_command(id: RequestId, params: &lsp_types::ExecuteCommandParams) -> Response {
    if params.command != lilyls::CONVERT_LY_COMMAND {
        return Response::new_err(
            id,
            ErrorCode::InvalidParams as i32,
            format!("unknown command: {}", params.command),
        );
    }
    let Some(uri_arg) = params.arguments.first().and_then(|value| value.as_str()) else {
        return Response::new_err(
            id,
            ErrorCode::InvalidParams as i32,
            "lilyforge.convertLy needs a document URI argument".to_owned(),
        );
    };
    match run_convert_ly(uri_arg) {
        Ok(()) => Response::new_ok(id, serde_json::Value::Null),
        Err(error) => Response::new_err(id, ErrorCode::InternalError as i32, error),
    }
}

/// Discovers a toolchain fresh (this is a rare, user-triggered action, not a hot path — no
/// caching of the registry across calls) and runs the real `convert-ly` against `uri`'s file on
/// disk via `lilybuild::apply_conversion`. `lilyls` cannot do this itself (`actions::convert`'s
/// own module documentation): it has no toolchain resolution and no process-spawning capability.
fn run_convert_ly(uri: &str) -> Result<(), String> {
    let path = lilycore::vfs::VfsPath::from_uri(uri).map_err(|error| error.to_string())?;

    let cache_dirs = lilycore::config::ConfigDirs::discover().map_err(|error| error.to_string())?;
    let mut registry = lilytool::ToolchainRegistry::new(cache_dirs.cache_dir().clone());
    let token = CancellationToken::new();
    registry
        .discover(&lilytool::DiscoveryOptions::default(), &token)
        .map_err(|error| error.to_string())?;
    let toolchain = registry
        .all()
        .first()
        .ok_or_else(|| "no LilyPond installation found".to_owned())?;
    let convert_ly =
        toolchain.companions().convert_ly.clone().ok_or_else(|| {
            "convert-ly was not found alongside the LilyPond installation".to_owned()
        })?;

    lilybuild::apply_conversion(&path, &convert_ly)
        .map(|_| ())
        .map_err(|error| error.to_string())
}
