// SPDX-License-Identifier: GPL-3.0-or-later

//! Proves the `ls` domain is a thin translation: for each handler tested, the exact JSON the
//! dispatcher returns must equal `serde_json::to_value` of a direct call to the matching
//! `LanguageServer` method, built and driven with the identical sequence of calls. Not a mock: a
//! real `LanguageServer`, the same way `crates/lilyls` tests itself (`lilyls::test_support`, reused
//! here rather than hand-rolling the same `lsp_types` fixtures a second time).
//!
//! Every `ls/*` handler that goes through `register_thin`/`register_thin_no_token`
//! (`src/ls_domain/mod.rs`) shares the exact same generated code, so one representative per macro
//! plus the two hand-written lifecycle/sync cases is a real, non-redundant proof of the pattern —
//! not a sampling of otherwise independently-written handlers.
//!
//! An integration test, like `tests/dispatch_pipeline.rs`, for the reason that one gives: this
//! crate has no library target, so `#[path]`-including the real module is how a test exercises the
//! actual code `main.rs` registers, not a lookalike.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::Request;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::Vfs;
use lilyls::test_support::{fake_did_open, fake_initialize_params};
use lilyls::{LanguageServer, ServerConfig};
use lsp_types::{
    CompletionContext, CompletionParams, CompletionTriggerKind, HoverParams, PartialResultParams,
    Position, TextDocumentIdentifier, TextDocumentPositionParams, WorkDoneProgressParams,
};

#[path = "../src/ls_domain/mod.rs"]
mod ls_domain;

const FIXTURE_URI: &str = "file:///fixture.ly";
const FIXTURE_TEXT: &str = "\\version \"2.24.0\"\n\\override Staff.NoteHead.\n{ c4 d4 e4 }\n";

/// A `LanguageServer`, driven directly (no dispatcher, no `ls` domain at all) through the exact
/// same `initialize`/`did_open` sequence [`dispatcher_with_fixture_open`] drives through it — the
/// "direct call" half of every comparison below.
fn direct_server_with_fixture_open() -> LanguageServer {
    let (vfs, _fs) = Vfs::in_memory();
    let mut server = LanguageServer::new(vfs, ServerConfig::default());
    server
        .initialize(fake_initialize_params())
        .expect("initialize succeeds with no workspace folders");
    server.did_open(fake_did_open(FIXTURE_URI, FIXTURE_TEXT));
    server
}

/// A `Dispatcher` with every `ls/*` handler registered, driven through the same sequence over its
/// own, independent `LanguageServer` — the "through the handler" half of every comparison below.
async fn dispatcher_with_fixture_open() -> Dispatcher {
    let (vfs, _fs) = Vfs::in_memory();
    let state = ls_domain::new_ls_state(vfs, ServerConfig::default(), Arc::new(EventBus::new(64)));
    let mut dispatcher = Dispatcher::new();
    ls_domain::register_ls_handlers(&mut dispatcher, &state);

    let init = dispatcher
        .dispatch(Request::new(
            "ls/initialize",
            serde_json::to_value(fake_initialize_params()).unwrap(),
        ))
        .await;
    assert!(
        init.outcome.into_std().is_ok(),
        "initialize should succeed through the handler exactly as it does directly"
    );

    let open = dispatcher
        .dispatch(Request::new(
            "ls/textDocument/didOpen",
            serde_json::to_value(fake_did_open(FIXTURE_URI, FIXTURE_TEXT)).unwrap(),
        ))
        .await;
    assert!(open.outcome.into_std().is_ok());

    dispatcher
}

fn fixture_uri() -> lsp_types::Uri {
    use std::str::FromStr as _;
    lsp_types::Uri::from_str(FIXTURE_URI).expect("valid file:// URI")
}

#[tokio::test]
async fn the_hover_handler_is_a_pure_translation() {
    let dispatcher = dispatcher_with_fixture_open().await;
    let direct = direct_server_with_fixture_open();

    // Line 1 ("\override Staff.NoteHead."), a column inside "NoteHead" — a real hover target per
    // the semantic model's `BuiltinDb`, but the *content* of the result is not what this test is about; only
    // that the two paths produce byte-for-byte identical JSON.
    let params = HoverParams {
        text_document_position_params: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: fixture_uri() },
            position: Position::new(1, 20),
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
    };

    let response = dispatcher
        .dispatch(Request::new(
            "ls/textDocument/hover",
            serde_json::to_value(&params).unwrap(),
        ))
        .await;
    let handler_result = response.outcome.into_std().expect("hover should not error");

    let direct_result = direct.hover(params, &CancellationToken::new());
    assert_eq!(
        handler_result,
        serde_json::to_value(&direct_result).unwrap()
    );
}

#[tokio::test]
async fn the_completion_handler_is_a_pure_translation() {
    let dispatcher = dispatcher_with_fixture_open().await;
    let direct = direct_server_with_fixture_open();

    // Right after the trigger character on line 1 — real completion context, same reasoning as
    // the hover test above: the comparison, not the content, is what is being proven.
    let params = CompletionParams {
        text_document_position: TextDocumentPositionParams {
            text_document: TextDocumentIdentifier { uri: fixture_uri() },
            position: Position::new(1, 24),
        },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
        context: Some(CompletionContext {
            trigger_kind: CompletionTriggerKind::TRIGGER_CHARACTER,
            trigger_character: Some(".".to_owned()),
        }),
    };

    let response = dispatcher
        .dispatch(Request::new(
            "ls/textDocument/completion",
            serde_json::to_value(&params).unwrap(),
        ))
        .await;
    let handler_result = response
        .outcome
        .into_std()
        .expect("completion should not error");

    let direct_result = direct.completion(params, &CancellationToken::new());
    assert_eq!(
        handler_result,
        serde_json::to_value(&direct_result).unwrap()
    );
}

#[tokio::test]
async fn the_folding_range_handler_no_token_variant_is_a_pure_translation() {
    // One representative of `register_thin_no_token` too, not only `register_thin` above.
    let dispatcher = dispatcher_with_fixture_open().await;
    let direct = direct_server_with_fixture_open();

    let params = lsp_types::FoldingRangeParams {
        text_document: TextDocumentIdentifier { uri: fixture_uri() },
        work_done_progress_params: WorkDoneProgressParams::default(),
        partial_result_params: PartialResultParams::default(),
    };

    let response = dispatcher
        .dispatch(Request::new(
            "ls/textDocument/foldingRange",
            serde_json::to_value(&params).unwrap(),
        ))
        .await;
    let handler_result = response
        .outcome
        .into_std()
        .expect("folding range should not error");

    let direct_result = direct.folding_range(params);
    assert_eq!(
        handler_result,
        serde_json::to_value(&direct_result).unwrap()
    );
}

#[tokio::test]
async fn a_malformed_params_payload_is_an_invalid_request_not_a_panic() {
    let dispatcher = dispatcher_with_fixture_open().await;

    let response = dispatcher
        .dispatch(Request::new(
            "ls/textDocument/hover",
            serde_json::json!({ "not": "a HoverParams" }),
        ))
        .await;
    assert!(response.outcome.into_std().is_err());
}

#[tokio::test]
async fn calling_initialize_twice_surfaces_the_language_servers_own_error() {
    let dispatcher = dispatcher_with_fixture_open().await; // already initialized once

    let response = dispatcher
        .dispatch(Request::new(
            "ls/initialize",
            serde_json::to_value(fake_initialize_params()).unwrap(),
        ))
        .await;
    assert!(
        response.outcome.into_std().is_err(),
        "a second `initialize` should surface `ServerError::AlreadyInitialized`, not succeed \
         silently or panic"
    );
}
