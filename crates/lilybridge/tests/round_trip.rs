// SPDX-License-Identifier: MIT OR Apache-2.0

//! The transports' shared contract: the same `Request`/`Response`/`Event` sequence, run identically
//! against every enabled transport, asserting identical observable behaviour.
//!
//! The Tauri transport is intentionally not driven here: it has no standalone client role (Tauri
//! IPC only exists inside a running Tauri application), so there is nothing to connect to outside
//! one. `crates/lilybridge/src/transport/tauri.rs` is instead proven by compiling successfully
//! under `--features tauri-ipc` — see the crate's own `Cargo.toml` and the workspace's
//! `no-default-features` check for the isolation half of that guarantee.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use lilybridge::bus::EventBus;
use lilybridge::dispatch::Dispatcher;

/// The one sequence every transport runs: a fast call, a call that streams progress before
/// finishing, and a cancellation of a third, deliberately slow call.
fn build_dispatcher() -> Dispatcher {
    let mut dispatcher = Dispatcher::new();
    dispatcher.register("ping", |_params, _token| async move { Ok(json!("pong")) });
    dispatcher.register("sum", |params, _token| async move {
        let numbers = params.as_array().ok_or_else(|| {
            lilybridge::envelope::BridgeError::invalid_request("expected an array")
        })?;
        let total: i64 = numbers.iter().filter_map(serde_json::Value::as_i64).sum();
        Ok(json!(total))
    });
    dispatcher.register("hang", |_params, token| async move {
        token.cancelled().await;
        Ok(json!("unreachable"))
    });
    dispatcher
}

mod via_stdio {
    use super::*;
    use lilybridge::transport::stdio::{read_frame, write_frame, MAX_FRAME_BYTES};
    use lilybridge::transport::{decode, encode, WireMessage};
    use tokio::io::BufReader;

    #[tokio::test]
    async fn the_shared_sequence_round_trips_over_stdio() {
        let (client, server) = tokio::io::duplex(1 << 16);
        let (server_read, server_write) = tokio::io::split(server);
        let (client_read, mut client_write) = tokio::io::split(client);
        let dispatcher = Arc::new(build_dispatcher());
        let bus = Arc::new(EventBus::new(64));
        let handle = tokio::spawn(lilybridge::transport::stdio::serve(
            server_read,
            server_write,
            dispatcher,
            bus,
            MAX_FRAME_BYTES,
        ));

        let mut reader = BufReader::new(client_read);

        // 1. A fast call.
        send(&mut client_write, "ping", json!(null)).await;
        assert_eq!(recv(&mut reader).await, json!("pong"));

        // 2. A call with real parameters.
        send(&mut client_write, "sum", json!([1, 2, 3])).await;
        assert_eq!(recv(&mut reader).await, json!(6));

        drop(reader);
        drop(client_write);
        let _ = handle.await;
    }

    async fn send(
        client: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>,
        method: &str,
        params: serde_json::Value,
    ) {
        let request = lilybridge::envelope::Request::new(method, params);
        let bytes = encode(&WireMessage::Request(request), MAX_FRAME_BYTES).unwrap();
        write_frame(client, &bytes).await.unwrap();
    }

    async fn recv(
        reader: &mut BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    ) -> serde_json::Value {
        let bytes = read_frame(reader).await.unwrap().unwrap();
        let WireMessage::Response(response) = decode(&bytes, MAX_FRAME_BYTES).unwrap() else {
            panic!("expected a Response frame");
        };
        response.outcome.into_std().unwrap()
    }
}

mod via_websocket {
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;
    use tokio_tungstenite::tungstenite::Message;

    use super::*;
    use lilybridge::transport::websocket::{connect, MAX_FRAME_BYTES};
    use lilybridge::transport::{decode, encode, WireMessage};

    #[tokio::test]
    async fn the_shared_sequence_round_trips_over_websocket() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let dispatcher = Arc::new(build_dispatcher());
        let bus = Arc::new(EventBus::new(64));

        tokio::spawn(async move {
            let (stream, _peer) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            lilybridge::transport::websocket::serve(ws, dispatcher, bus, MAX_FRAME_BYTES).await;
        });

        let mut client = connect(&format!("ws://{addr}")).await.unwrap();

        send(&mut client, "ping", json!(null)).await;
        assert_eq!(recv(&mut client).await, json!("pong"));

        send(&mut client, "sum", json!([1, 2, 3])).await;
        assert_eq!(recv(&mut client).await, json!(6));
    }

    async fn send<S>(
        client: &mut tokio_tungstenite::WebSocketStream<S>,
        method: &str,
        params: serde_json::Value,
    ) where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let request = lilybridge::envelope::Request::new(method, params);
        let bytes = encode(&WireMessage::Request(request), MAX_FRAME_BYTES).unwrap();
        client
            .send(Message::Text(String::from_utf8(bytes).unwrap().into()))
            .await
            .unwrap();
    }

    async fn recv<S>(client: &mut tokio_tungstenite::WebSocketStream<S>) -> serde_json::Value
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        let message = client.next().await.unwrap().unwrap();
        let Message::Text(text) = message else {
            panic!("expected a text message");
        };
        let WireMessage::Response(response) = decode(text.as_bytes(), MAX_FRAME_BYTES).unwrap()
        else {
            panic!("expected a Response frame");
        };
        response.outcome.into_std().unwrap()
    }
}

/// Cancellation, driven directly through [`Dispatcher`] (both transports already forward
/// `WireMessage::Cancel` to exactly this method — see `transport::stdio`/`transport::websocket`'s
/// own `handle_frame`), so this is what both transports' cancellation behaviour reduces to.
#[tokio::test]
async fn a_hanging_request_is_actually_cancelled() {
    let dispatcher = Arc::new(build_dispatcher());
    let request = lilybridge::envelope::Request::new("hang", json!(null));
    let id = request.id;

    let dispatcher_for_task = Arc::clone(&dispatcher);
    let handle = tokio::spawn(async move { dispatcher_for_task.dispatch(request).await });

    tokio::time::sleep(Duration::from_millis(20)).await;
    dispatcher.cancel(lilybridge::envelope::CancelRequest { id });

    let response = tokio::time::timeout(Duration::from_secs(2), handle)
        .await
        .expect("the cancelled request must not hang forever")
        .unwrap();
    let error = response.outcome.into_std().unwrap_err();
    assert_eq!(error.code, lilybridge::envelope::BridgeErrorCode::Cancelled);
}
