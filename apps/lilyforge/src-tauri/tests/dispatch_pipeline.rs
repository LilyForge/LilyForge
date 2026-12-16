// SPDX-License-Identifier: GPL-3.0-or-later

//! Proves the `tauri-ipc` transport (`crates/lilybridge/src/transport/tauri.rs`) actually works end
//! to end inside a real Tauri process, not only in `lilybridge`'s own tests.
//!
//! This is an integration test rather than a unit test in `main.rs` on purpose: `apps/lilyforge`
//! has no library target (applications are leaves, `docs/ARCHITECTURE.md` §2.1(4)), so an
//! integration test cannot `use` `main.rs`'s private modules. It includes the real
//! `src/commands.rs` by path instead of retyping it, so this test exercises the exact command
//! functions `main.rs` registers, not a lookalike.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::Request;
use lilybridge::handlers::{register_shell_handlers, ShellDirs, ShellState};
use lilycore::config::ConfigDirs;
use serde_json::{json, Value};
use tauri::ipc::{CallbackFn, InvokeBody};
use tauri::test::{get_ipc_response, mock_builder, INVOKE_KEY};
use tauri::webview::InvokeRequest;

#[path = "../src/commands.rs"]
mod commands;

/// Isolate every directory `lilybridge::handlers` touches from the developer's real home
/// directory, exactly as `crates/lilybridge/src/handlers.rs`'s own tests do.
fn isolate_platform_dirs() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().to_str().expect("utf8 tmp path");
    std::env::set_var(ConfigDirs::CONFIG_DIR_VAR, format!("{path}/config"));
    std::env::set_var(ConfigDirs::CACHE_DIR_VAR, format!("{path}/cache"));
    std::env::set_var(ConfigDirs::DATA_DIR_VAR, format!("{path}/data"));
    dir
}

// See `src/main.rs`'s identical allowance: `generate_handler!`'s own expansion, not this
// function's code, is what clippy sees as "an item after a statement".
#[allow(clippy::items_after_statements)]
fn build_app() -> tauri::App<tauri::test::MockRuntime> {
    let dirs = ShellDirs::discover().expect("platform directories resolve");
    let mut dispatcher = Dispatcher::new();
    register_shell_handlers(
        &mut dispatcher,
        &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
    );

    mock_builder()
        .manage(Arc::new(dispatcher))
        .invoke_handler(tauri::generate_handler![
            commands::dispatch_request,
            commands::cancel_request,
            commands::relaunch_in_safe_mode,
            commands::finish_shutdown,
            // The three native platform commands.
            // Registered here for the same reason as the four above: this test includes the real
            // `src/commands.rs`, and a command `main.rs` registers but this list omits is dead
            // code in this target — which is both a warning and, more importantly, a silent gap
            // between what the application exposes and what this test claims to exercise.
            commands::reveal_path,
            commands::open_external,
            commands::platform_capabilities,
        ])
        .build(tauri::generate_context!())
        .expect("the app builds against this crate's own tauri.conf.json")
}

fn invoke(
    webview: &tauri::WebviewWindow<tauri::test::MockRuntime>,
    cmd: &str,
    args: Value,
) -> Value {
    let response = get_ipc_response(
        webview,
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: if cfg!(any(windows, target_os = "android")) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .expect("a valid URL"),
            body: InvokeBody::Json(args),
            headers: tauri::http::HeaderMap::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    )
    .expect("the command itself never returns a Tauri-level error (the uniform error model)");
    response
        .deserialize::<Value>()
        .expect("dispatch_request always replies with a JSON Response<Value>")
}

#[test]
fn dispatch_request_round_trips_a_real_call_over_real_tauri_ipc() {
    let _dirs = isolate_platform_dirs();
    let app = build_app();
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .expect("the main window from tauri.conf.json builds");

    // An unknown method: proves the whole chain (Tauri command -> Dispatcher -> uniform error
    // model) rather than only a happy path a stub could also satisfy.
    let request = Request::new("nope/not-a-real-method", Value::Null);
    let response = invoke(&webview, "dispatch_request", json!({ "request": request }));
    assert_eq!(
        response["outcome"]["status"], "error",
        "response was: {response}"
    );
    assert_eq!(
        response["outcome"]["error"]["code"], "method-not-found",
        "response was: {response}"
    );

    // A method this shell really does register: proves a
    // registered handler's result crosses the same real IPC round trip, not just the error path.
    let request = Request::new("project/restore-session", Value::Null);
    let response = invoke(&webview, "dispatch_request", json!({ "request": request }));
    assert_eq!(
        response["outcome"]["status"], "ok",
        "response was: {response}"
    );
    assert!(
        response["outcome"]["result"]["project"].is_null(),
        "a fresh temporary directory has no recent projects; response was: {response}"
    );
}

#[test]
fn cancel_request_over_real_tauri_ipc_for_an_unknown_id_is_a_harmless_no_op() {
    let _dirs = isolate_platform_dirs();
    let app = build_app();
    let webview = tauri::WebviewWindowBuilder::new(&app, "main", tauri::WebviewUrl::default())
        .build()
        .expect("the main window from tauri.conf.json builds");

    let response = get_ipc_response(
        &webview,
        InvokeRequest {
            cmd: "cancel_request".into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            url: if cfg!(any(windows, target_os = "android")) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .expect("a valid URL"),
            body: InvokeBody::Json(json!({ "cancel": { "id": 9999 } })),
            headers: tauri::http::HeaderMap::default(),
            invoke_key: INVOKE_KEY.to_string(),
        },
    );
    assert!(response.is_ok(), "cancelling an unknown id must not error");
}
