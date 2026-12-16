// SPDX-License-Identifier: MIT OR Apache-2.0

//! The WebSocket transport: the same [`super::WireMessage`] envelope as every other transport, each
//! one carried as one WebSocket text message — no length-prefixing needed, since the WebSocket
//! framing already delimits messages.

use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream, ToSocketAddrs};
use tokio::sync::Mutex as AsyncMutex;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;

use crate::bus::{EventBus, TopicFilter};
use crate::dispatch::Dispatcher;
use crate::envelope::Event;

use super::{decode, encode, WireMessage, DEFAULT_MAX_FRAME_BYTES};

/// The default per-frame size limit for this transport.
pub const MAX_FRAME_BYTES: usize = DEFAULT_MAX_FRAME_BYTES;

/// Accept connections on `addr`, serving each one on its own task until it closes.
///
/// # Errors
///
/// Whatever binding the listener reports.
pub async fn listen(
    addr: impl ToSocketAddrs,
    dispatcher: Arc<Dispatcher>,
    bus: Arc<EventBus>,
    max_frame_bytes: usize,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(addr).await?;
    loop {
        let (stream, peer) = listener.accept().await?;
        let dispatcher = Arc::clone(&dispatcher);
        let bus = Arc::clone(&bus);
        tokio::spawn(async move {
            match tokio_tungstenite::accept_async(stream).await {
                Ok(ws) => serve(ws, dispatcher, bus, max_frame_bytes).await,
                Err(error) => tracing::warn!(%peer, %error, "WebSocket handshake failed"),
            }
        });
    }
}

/// Serve the boundary protocol over an already-established WebSocket connection. Returns once the
/// peer closes the connection or a fatal protocol error occurs.
pub async fn serve<S>(
    ws: WebSocketStream<S>,
    dispatcher: Arc<Dispatcher>,
    bus: Arc<EventBus>,
    max_frame_bytes: usize,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (write, mut read) = ws.split();
    let write = Arc::new(AsyncMutex::new(write));

    let event_write = Arc::clone(&write);
    let mut events = bus.subscribe(TopicFilter::all());
    let event_task = tokio::spawn(async move {
        while let Some(delivery) = events.recv().await {
            let event = match delivery {
                crate::bus::Delivery::Event(event) => event,
                crate::bus::Delivery::Elided { count } => Event {
                    topic: "$/elided".to_owned(),
                    payload: serde_json::json!({ "count": count }),
                    sequence: 0,
                },
            };
            let Ok(bytes) = encode(&WireMessage::Event(event), max_frame_bytes) else {
                continue;
            };
            let Ok(text) = String::from_utf8(bytes) else {
                continue;
            };
            let mut sink = event_write.lock().await;
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    while let Some(message) = read.next().await {
        let message = match message {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!(%error, "WebSocket read failed; closing");
                break;
            }
        };
        let bytes: Vec<u8> = match message {
            Message::Text(text) => text.as_bytes().to_vec(),
            Message::Binary(bytes) => bytes.to_vec(),
            Message::Close(_) => break,
            Message::Ping(_) | Message::Pong(_) | Message::Frame(_) => continue,
        };

        let dispatcher = Arc::clone(&dispatcher);
        let write = Arc::clone(&write);
        tokio::spawn(async move {
            handle_frame(&bytes, max_frame_bytes, &dispatcher, &write).await;
        });
    }

    event_task.abort();
}

type WriteHalf<S> = futures_util::stream::SplitSink<WebSocketStream<S>, Message>;

async fn handle_frame<S>(
    bytes: &[u8],
    max_frame_bytes: usize,
    dispatcher: &Dispatcher,
    write: &AsyncMutex<WriteHalf<S>>,
) where
    S: AsyncRead + AsyncWrite + Unpin + Send,
{
    let message = match decode(bytes, max_frame_bytes) {
        Ok(message) => message,
        Err(error) => {
            tracing::warn!(%error, "dropped a malformed WebSocket frame");
            return;
        }
    };

    match message {
        WireMessage::Request(request) => {
            let response = dispatcher.dispatch(request).await;
            if let Ok(encoded) = encode(&WireMessage::Response(response), max_frame_bytes) {
                if let Ok(text) = String::from_utf8(encoded) {
                    let mut sink = write.lock().await;
                    let _ = sink.send(Message::Text(text.into())).await;
                }
            }
        }
        WireMessage::Cancel(cancel) => dispatcher.cancel(cancel),
        WireMessage::Response(_) | WireMessage::Event(_) => {
            tracing::warn!(
                "a WebSocket server received a Response/Event frame from its peer; ignored"
            );
        }
    }
}

/// Connect to `addr` as a client, for tests and for any tool driving this transport directly.
///
/// # Errors
///
/// Whatever the connection or the WebSocket handshake reports.
pub async fn connect(
    addr: &str,
) -> Result<
    WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>,
    tokio_tungstenite::tungstenite::Error,
> {
    let (ws, _response) = tokio_tungstenite::connect_async(addr).await?;
    Ok(ws)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::json;

    use super::*;
    use crate::envelope::Request;

    #[tokio::test]
    async fn a_request_round_trips_over_a_real_tcp_websocket_connection() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let mut dispatcher = Dispatcher::new();
        dispatcher.register("echo", |params, _token| async move { Ok(params) });
        let dispatcher = Arc::new(dispatcher);
        let bus = Arc::new(EventBus::new(16));

        let server_dispatcher = Arc::clone(&dispatcher);
        let server_bus = Arc::clone(&bus);
        tokio::spawn(async move {
            let (stream, _peer) = listener.accept().await.unwrap();
            let ws = tokio_tungstenite::accept_async(stream).await.unwrap();
            serve(ws, server_dispatcher, server_bus, MAX_FRAME_BYTES).await;
        });

        let mut client = connect(&format!("ws://{addr}")).await.unwrap();
        let bytes = encode(
            &WireMessage::Request(Request::new("echo", json!({"ping": 1}))),
            MAX_FRAME_BYTES,
        )
        .unwrap();
        client
            .send(Message::Text(String::from_utf8(bytes).unwrap().into()))
            .await
            .unwrap();

        let reply = client.next().await.unwrap().unwrap();
        let Message::Text(text) = reply else {
            panic!("expected a text message");
        };
        let WireMessage::Response(response) = decode(text.as_bytes(), MAX_FRAME_BYTES).unwrap()
        else {
            panic!("expected a Response frame");
        };
        assert_eq!(response.outcome.into_std().unwrap(), json!({"ping": 1}));
    }
}
