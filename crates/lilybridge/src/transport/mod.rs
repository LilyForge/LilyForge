// SPDX-License-Identifier: MIT OR Apache-2.0

//! Transports: adapters over [`crate::dispatch::Dispatcher`] and [`crate::bus::EventBus`], never
//! variants of the protocol — the same [`WireMessage`] crosses stdio, WebSocket and, behind the
//! `tauri-ipc` feature, Tauri IPC.
//!
//! **A size limit on every frame.** [`DEFAULT_MAX_FRAME_BYTES`] is the default; [`encode`] and
//! [`decode`] both enforce whatever limit their caller passes, returning
//! [`crate::envelope::BridgeErrorCode::MessageTooLarge`] rather than truncating or panicking.

pub mod stdio;
pub mod websocket;

#[cfg(feature = "tauri-ipc")]
pub mod tauri;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::envelope::{BridgeError, CancelRequest, Event, Request, Response};

/// The default per-frame size limit: 16 MiB. Generous for a `BuildOutcomeDto` with a large log,
/// far below what a runaway or hostile peer could otherwise make a server buffer.
pub const DEFAULT_MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// The one shape that crosses any transport: a call, a reply, a published event, or a
/// cancellation notification. Every transport encodes and decodes exactly this type — nothing
/// transport-specific leaks into it, which is what makes "one shared dispatch function" true.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum WireMessage {
    /// A call.
    Request(Request<Value>),
    /// A reply.
    Response(Response<Value>),
    /// A published event.
    Event(Event<Value>),
    /// A cancellation notification.
    Cancel(CancelRequest),
}

/// Serialise `message` as compact JSON, refusing anything over `max_frame_bytes`.
///
/// # Errors
///
/// [`BridgeError::message_too_large`] if the encoded form exceeds `max_frame_bytes`;
/// [`BridgeError::internal`] if serialisation itself fails (a defect in a handler's payload, never
/// expected in practice, and reported rather than panicking per §1.4).
pub fn encode(message: &WireMessage, max_frame_bytes: usize) -> Result<Vec<u8>, BridgeError> {
    let bytes = serde_json::to_vec(message)
        .map_err(|error| BridgeError::internal(format!("failed to encode a frame: {error}")))?;
    if bytes.len() > max_frame_bytes {
        return Err(BridgeError::message_too_large(max_frame_bytes, bytes.len()));
    }
    Ok(bytes)
}

/// Deserialise `bytes` into a [`WireMessage`], refusing anything over `max_frame_bytes` before
/// even attempting to parse it.
///
/// # Errors
///
/// [`BridgeError::message_too_large`] if `bytes` exceeds `max_frame_bytes`;
/// [`BridgeError::invalid_request`] if it is not a well-formed [`WireMessage`] — a malformed
/// frame, per *Error handling*, when the correlation id (if any) can still be recovered from the
/// same bytes as a best effort by the caller, and a logged, dropped frame otherwise.
pub fn decode(bytes: &[u8], max_frame_bytes: usize) -> Result<WireMessage, BridgeError> {
    if bytes.len() > max_frame_bytes {
        return Err(BridgeError::message_too_large(max_frame_bytes, bytes.len()));
    }
    serde_json::from_slice(bytes)
        .map_err(|error| BridgeError::invalid_request(format!("malformed frame: {error}")))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::json;

    use super::*;
    use crate::envelope::CorrelationId;

    #[test]
    fn a_request_round_trips_through_encode_and_decode() {
        let message = WireMessage::Request(Request::new("echo", json!({"a": 1})));
        let bytes = encode(&message, DEFAULT_MAX_FRAME_BYTES).unwrap();
        let decoded = decode(&bytes, DEFAULT_MAX_FRAME_BYTES).unwrap();
        assert!(matches!(decoded, WireMessage::Request(request) if request.method == "echo"));
    }

    #[test]
    fn a_frame_over_the_limit_is_refused_on_encode() {
        let message = WireMessage::Request(Request::new("echo", json!("x".repeat(1000))));
        let error = encode(&message, 10).unwrap_err();
        assert_eq!(
            error.code,
            crate::envelope::BridgeErrorCode::MessageTooLarge
        );
    }

    #[test]
    fn a_frame_over_the_limit_is_refused_on_decode_before_parsing() {
        let bytes = vec![b'{'; 1000];
        let error = decode(&bytes, 10).unwrap_err();
        assert_eq!(
            error.code,
            crate::envelope::BridgeErrorCode::MessageTooLarge
        );
    }

    #[test]
    fn a_malformed_frame_is_a_typed_error_not_a_panic() {
        let error = decode(b"not json", DEFAULT_MAX_FRAME_BYTES).unwrap_err();
        assert_eq!(error.code, crate::envelope::BridgeErrorCode::InvalidRequest);
    }

    #[test]
    fn a_cancel_notification_round_trips() {
        let message = WireMessage::Cancel(CancelRequest {
            id: CorrelationId::from_raw(5),
        });
        let bytes = encode(&message, DEFAULT_MAX_FRAME_BYTES).unwrap();
        let decoded = decode(&bytes, DEFAULT_MAX_FRAME_BYTES).unwrap();
        assert!(matches!(decoded, WireMessage::Cancel(cancel) if cancel.id.as_raw() == 5));
    }
}
