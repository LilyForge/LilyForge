// SPDX-License-Identifier: GPL-3.0-or-later

//! `ls/initialize`, `ls/initialized`, `ls/shutdown` — the three methods `LanguageServer`'s own
//! lifecycle actually has (`crates/lilyls/src/server.rs`). Each is still a thin translation, just
//! not through the parent module's macros: `initialize` returns a `Result`, not a bare `Option`,
//! and needs its own error mapping; `initialized`/`shutdown` take no params to deserialise at all.

use std::sync::Arc;

use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::BridgeError;

use super::LsState;

pub(super) fn register(dispatcher: &mut Dispatcher, state: &Arc<LsState>) {
    let for_initialize = Arc::clone(state);
    dispatcher.register("ls/initialize", move |params, _token| {
        let state = Arc::clone(&for_initialize);
        async move {
            let params: lsp_types::InitializeParams =
                serde_json::from_value(params).map_err(|error| {
                    BridgeError::invalid_request(format!("malformed params: {error}"))
                })?;
            let result = state
                .server
                .lock()
                .await
                .initialize(params)
                .map_err(|error| BridgeError::invalid_request(error.to_string()))?;
            serde_json::to_value(&result).map_err(|error| {
                BridgeError::internal(format!("cannot encode a response: {error}"))
            })
        }
    });

    let for_initialized = Arc::clone(state);
    dispatcher.register("ls/initialized", move |_params, _token| {
        let state = Arc::clone(&for_initialized);
        async move {
            state.server.lock().await.initialized();
            Ok(serde_json::json!({}))
        }
    });

    let for_shutdown = Arc::clone(state);
    dispatcher.register("ls/shutdown", move |_params, _token| {
        let state = Arc::clone(&for_shutdown);
        async move {
            state.server.lock().await.shutdown();
            Ok(serde_json::json!({}))
        }
    });
}
