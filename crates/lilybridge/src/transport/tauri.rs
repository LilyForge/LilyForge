// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Tauri IPC transport, behind the `tauri-ipc` feature and never in the default feature set —
//! see this crate's own charter in `src/lib.rs` for why the **Rust** crate compiles without Node
//! even though a full Tauri application does not.
//!
//! A thin adapter: two `#[tauri::command]`s translating Tauri's own command mechanism into a call
//! through [`crate::dispatch::Dispatcher`] — the same function stdio and WebSocket call — plus one
//! function forwarding [`crate::bus::EventBus`] deliveries onto Tauri's own event system.
//!
//! **[`dispatch_request`] and [`cancel_request`] are a reference implementation, not something a
//! consuming application registers directly.** Tauri v2's ACL attributes a command to the crate
//! that defines it: a command reachable only from outside the application's own crate resolves to
//! no permission manifest at all and every call is refused before either function body runs
//! (`"not allowed. Plugin not found"`). `apps/lilyforge/src-tauri/src/commands.rs` defines its own
//! byte-for-byte equivalent pair, so Tauri's build-time ACL scan attributes them to the application
//! itself — the ordinary shape of every Tauri app's own commands, no plugin manifest required.
//! These two functions remain here as the documented, tested shape every such wrapper must match,
//! and as the transport `apps/lilyforge-cli` or a future non-Tauri consumer of this same dispatch
//! logic can still call directly; only the Tauri **command** registration itself cannot cross the
//! crate boundary.

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, Emitter, Runtime, State};

use crate::bus::{EventBus, TopicFilter};
use crate::dispatch::Dispatcher;
use crate::envelope::{CancelRequest, Event, Request, Response};

/// The Tauri event name every forwarded [`crate::bus::Delivery`] is emitted under. A frontend
/// filters by [`Event::topic`] inside the payload, exactly as it would over stdio or WebSocket —
/// Tauri's own event names are not used as a second, parallel topic system.
pub const TAURI_EVENT_NAME: &str = "lilybridge://event";

/// Dispatch one request through the shared [`Dispatcher`] Tauri has been given via
/// [`tauri::Manager::manage`].
///
/// # Errors
///
/// Never: a dispatch failure is carried inside the returned [`Response`]'s
/// [`crate::envelope::BridgeError`], per this crate's uniform error model, not as a Tauri command
/// error — a frontend handles it identically whichever transport produced it.
#[tauri::command]
pub async fn dispatch_request(
    dispatcher: State<'_, Arc<Dispatcher>>,
    request: Request<Value>,
) -> Result<Response<Value>, ()> {
    Ok(dispatcher.dispatch(request).await)
}

/// Cancel an in-flight request. A notification, like every transport's cancel path: no result to
/// report either way.
// `State<'_, T>` by value, not `&State`, because that is the exact parameter shape Tauri's own
// `#[tauri::command]` extraction expects — this is a framework constraint, not a missed borrow.
#[allow(clippy::needless_pass_by_value)]
#[tauri::command]
pub fn cancel_request(dispatcher: State<'_, Arc<Dispatcher>>, cancel: CancelRequest) {
    dispatcher.cancel(cancel);
}

/// Forward every [`EventBus`] delivery to the frontend as a Tauri event, until `app` itself shuts
/// down. The returned handle's task is not awaited by this function; the caller manages its
/// lifetime alongside the application's own.
///
/// # Every event is emitted on the main thread
///
/// `Emitter::emit` holds Tauri's webview-table lock while it evaluates the listener script in each
/// webview. With Tauri's `tracing` feature, which the IDE enables, that evaluation *waits* for the
/// main thread when called from any other thread — and the main thread may at that moment be
/// serving an IPC request whose first step is taking the same lock. Neither can proceed: the
/// application froze this way on 2026-09-15 while a position slider sent requests and playback
/// published state, both many times a second (a stack sample showed the main thread in
/// `AppManager::get_webview` and this task in `Webview::eval`). On the main thread the script is
/// evaluated inline and nothing waits, so the forwarder hands each emit to it and awaits the
/// hand-over without holding anything — which also keeps the bus's own backpressure.
pub fn spawn_event_forwarder<R: Runtime>(
    app: AppHandle<R>,
    bus: Arc<EventBus>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut events = bus.subscribe(TopicFilter::all());
        while let Some(delivery) = events.recv().await {
            let event = match delivery {
                crate::bus::Delivery::Event(event) => event,
                crate::bus::Delivery::Elided { count } => Event {
                    topic: "$/elided".to_owned(),
                    payload: serde_json::json!({ "count": count }),
                    sequence: 0,
                },
            };
            let (sender, outcome) = tokio::sync::oneshot::channel();
            let handle = app.clone();
            let scheduled = app.run_on_main_thread(move || {
                let _ = sender.send(handle.emit(TAURI_EVENT_NAME, &event).is_ok());
            });
            if scheduled.is_err() {
                // The event loop has gone: the application is closing, and nothing is listening.
                return;
            }
            if !matches!(outcome.await, Ok(true)) {
                tracing::warn!("failed to emit a lilybridge event over Tauri IPC");
            }
        }
    })
}
