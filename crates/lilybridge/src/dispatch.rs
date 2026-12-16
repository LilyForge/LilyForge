// SPDX-License-Identifier: MIT OR Apache-2.0

//! The one shared dispatch function every transport calls through: [`Dispatcher`].
//!
//! A transport's whole job is framing bytes into a [`Request<Value>`] and a [`Response<Value>`]
//! back out; the actual routing, cancellation and version checking happen exactly once, here, so
//! stdio, WebSocket and Tauri IPC cannot diverge in behaviour.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use serde_json::Value;

use lilycore::cancel::CancellationToken;

use crate::envelope::{
    BridgeError, CancelRequest, CorrelationId, ProtocolVersion, Request, Response,
};

/// A handler's return type: the raw JSON result, or the [`BridgeError`] that explains why there
/// is none.
pub type HandlerResult = Result<Value, BridgeError>;

type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// A registered method handler: JSON parameters and a cancellation token in, a JSON result or a
/// [`BridgeError`] out.
type HandlerFn = Arc<dyn Fn(Value, CancellationToken) -> BoxFuture<HandlerResult> + Send + Sync>;

/// Routes [`Request`]s to registered handlers, threading cancellation through
/// [`lilycore::cancel::CancellationToken`] (AC-3) rather than inventing a parallel cancellation
/// story.
pub struct Dispatcher {
    handlers: HashMap<String, HandlerFn>,
    /// Every in-flight request's cancellation token, by id — what [`Dispatcher::cancel`] looks
    /// up. Entries are removed as soon as the request finishes, so a `CancelRequest` racing a
    /// request's own completion finds nothing and is correctly a no-op.
    in_flight: Mutex<HashMap<CorrelationId, CancellationToken>>,
    root: CancellationToken,
}

impl std::fmt::Debug for Dispatcher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Dispatcher")
            .field("methods", &self.handlers.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl Default for Dispatcher {
    fn default() -> Self {
        Self::new()
    }
}

impl Dispatcher {
    /// A dispatcher with no methods registered.
    #[must_use]
    pub fn new() -> Self {
        Self {
            handlers: HashMap::new(),
            in_flight: Mutex::new(HashMap::new()),
            root: CancellationToken::new(),
        }
    }

    /// Register a handler for `method`. Overwrites any handler previously registered for the same
    /// name — the last registration wins, which is only ever a concern during a server's own
    /// start-up wiring.
    pub fn register<F, Fut>(&mut self, method: impl Into<String>, handler: F)
    where
        F: Fn(Value, CancellationToken) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = HandlerResult> + Send + 'static,
    {
        self.handlers.insert(
            method.into(),
            Arc::new(move |params, token| Box::pin(handler(params, token))),
        );
    }

    /// Dispatch one request: version-check it, find its handler, run it to completion or until
    /// cancelled, and produce the matching [`Response`].
    ///
    /// Never panics: an unknown method, a version mismatch, and a handler that returns an `Err`
    /// all become an ordinary [`Response`] carrying a [`BridgeError`], never a propagated failure.
    pub async fn dispatch(&self, request: Request<Value>) -> Response<Value> {
        tracing::debug!(
            id = request.id.as_raw(),
            method = %request.method,
            "dispatching a request"
        );

        if !request
            .protocol_version
            .is_compatible_with(ProtocolVersion::CURRENT)
        {
            return Response::err(
                request.id,
                BridgeError::version_mismatch(format!(
                    "this server supports protocol {}; the request named {}",
                    ProtocolVersion::CURRENT,
                    request.protocol_version
                )),
            );
        }

        let Some(handler) = self.handlers.get(&request.method).cloned() else {
            return Response::err(request.id, BridgeError::method_not_found(&request.method));
        };

        let token = self.root.child();
        {
            let mut in_flight = self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            in_flight.insert(request.id, token.clone());
        }

        let outcome = tokio::select! {
            biased;
            () = token.cancelled() => Err(BridgeError::cancelled()),
            result = handler(request.params, token.clone()) => result,
        };

        {
            let mut in_flight = self
                .in_flight
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            in_flight.remove(&request.id);
        }

        tracing::debug!(
            id = request.id.as_raw(),
            method = %request.method,
            ok = outcome.is_ok(),
            "request finished"
        );

        match outcome {
            Ok(result) => Response::ok(request.id, result),
            Err(error) => Response::err(request.id, error),
        }
    }

    /// Handle a [`CancelRequest`] notification: cancel the named in-flight request, or do nothing
    /// if it is unknown or has already finished — never an error either way.
    pub fn cancel(&self, request: CancelRequest) {
        let in_flight = self
            .in_flight
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(token) = in_flight.get(&request.id) {
            token.cancel();
        }
    }

    /// Cancel every request currently in flight.
    ///
    /// Called once, on application shutdown — a clean shutdown, not an abrupt process kill: every
    /// handler already threads its per-request token through to any cancellable domain operation it
    /// starts (AC-3) via [`CancellationToken::child`], so cancelling the root cascades to all of
    /// them without a second, parallel shutdown signal. A dispatcher that has already stopped
    /// accepting new requests may call this and then wait for [`Dispatcher::dispatch`] calls
    /// already in progress to return, which they do promptly: `dispatch`'s own `tokio::select!`
    /// races the handler against exactly this cancellation.
    pub fn shutdown(&self) {
        self.root.cancel();
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::envelope::Outcome;

    fn request(method: &str, params: Value) -> Request<Value> {
        Request::new(method, params)
    }

    #[tokio::test]
    async fn an_unknown_method_is_a_typed_error_not_a_panic() {
        let dispatcher = Dispatcher::new();
        let response = dispatcher.dispatch(request("nope", json!(null))).await;
        assert!(matches!(
            response.outcome,
            Outcome::Error { error } if error.code == crate::envelope::BridgeErrorCode::MethodNotFound
        ));
    }

    #[tokio::test]
    async fn a_registered_handler_echoes_its_params() {
        let mut dispatcher = Dispatcher::new();
        dispatcher.register("echo", |params, _token| async move { Ok(params) });

        let response = dispatcher.dispatch(request("echo", json!({"x": 1}))).await;
        assert_eq!(response.outcome.into_std().unwrap(), json!({"x": 1}));
    }

    #[tokio::test]
    async fn a_version_mismatched_request_is_refused_before_the_handler_runs() {
        let mut dispatcher = Dispatcher::new();
        dispatcher.register("m", |_params, _token| async move { Ok(json!("ran")) });

        let mut request = request("m", json!(null));
        request.protocol_version = ProtocolVersion::new(99, 0);
        let response = dispatcher.dispatch(request).await;
        assert!(matches!(
            response.outcome,
            Outcome::Error { error } if error.code == crate::envelope::BridgeErrorCode::VersionMismatch
        ));
    }

    #[tokio::test]
    async fn cancelling_an_unknown_id_is_a_no_op() {
        let dispatcher = Dispatcher::new();
        dispatcher.cancel(CancelRequest {
            id: CorrelationId::from_raw(9999),
        });
        // No panic, no observable effect: the assertion is that we got here at all.
    }

    #[tokio::test]
    async fn cancelling_an_in_flight_request_stops_it_with_a_cancelled_error() {
        let dispatcher = Arc::new({
            let mut dispatcher = Dispatcher::new();
            dispatcher.register("slow", |_params, token| async move {
                token.cancelled().await;
                Ok(json!("should never get here"))
            });
            dispatcher
        });

        let mut request = request("slow", json!(null));
        let id = CorrelationId::next();
        request.id = id;

        let dispatcher_for_task = Arc::clone(&dispatcher);
        let handle = tokio::spawn(async move { dispatcher_for_task.dispatch(request).await });

        // Give the handler a moment to register itself as in-flight before cancelling it.
        tokio::time::sleep(Duration::from_millis(20)).await;
        dispatcher.cancel(CancelRequest { id });

        let response = handle.await.unwrap();
        assert!(matches!(
            response.outcome,
            Outcome::Error { error } if error.code == crate::envelope::BridgeErrorCode::Cancelled
        ));
    }

    #[tokio::test]
    async fn shutdown_cancels_every_in_flight_request() {
        let dispatcher = Arc::new({
            let mut dispatcher = Dispatcher::new();
            dispatcher.register("slow", |_params, token| async move {
                token.cancelled().await;
                Ok(json!("should never get here"))
            });
            dispatcher
        });

        let mut first = request("slow", json!(null));
        first.id = CorrelationId::next();
        let mut second = request("slow", json!(null));
        second.id = CorrelationId::next();

        let handle_a = tokio::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            async move { dispatcher.dispatch(first).await }
        });
        let handle_b = tokio::spawn({
            let dispatcher = Arc::clone(&dispatcher);
            async move { dispatcher.dispatch(second).await }
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        dispatcher.shutdown();

        for handle in [handle_a, handle_b] {
            let response = handle.await.unwrap();
            assert!(matches!(
                response.outcome,
                Outcome::Error { error } if error.code == crate::envelope::BridgeErrorCode::Cancelled
            ));
        }
    }
}
