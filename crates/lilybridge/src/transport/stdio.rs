// SPDX-License-Identifier: MIT OR Apache-2.0

//! The stdio transport: `Content-Length: N\r\n\r\n<json>` framing, matching the convention
//! `apps/lilyls-server` already established for its own stdio transport (via `lsp-server`), so a
//! user running both binaries side by side sees one framing style. No dependency on `lsp-server`
//! itself — it is confined to that one binary (`docs/DEPENDENCIES.md` §3.20), and this protocol is
//! not LSP.

use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::Mutex as AsyncMutex;

use crate::bus::{EventBus, TopicFilter};
use crate::dispatch::Dispatcher;
use crate::envelope::Event;

use super::{decode, encode, WireMessage, DEFAULT_MAX_FRAME_BYTES};

/// Write one `Content-Length`-framed message.
///
/// # Errors
///
/// Whatever the underlying writer reports.
pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    bytes: &[u8],
) -> std::io::Result<()> {
    writer
        .write_all(format!("Content-Length: {}\r\n\r\n", bytes.len()).as_bytes())
        .await?;
    writer.write_all(bytes).await?;
    writer.flush().await
}

/// Read one `Content-Length`-framed message's body. `Ok(None)` on a clean end of stream before
/// any header bytes arrive — the ordinary way a peer closes its side.
///
/// # Errors
///
/// Whatever the underlying reader reports, or [`std::io::ErrorKind::InvalidData`] if the header
/// block is malformed (no `Content-Length`, or a value that is not a number) — a case not modelled
/// as a [`crate::envelope::BridgeError`] because there is no correlation id to reply to yet; the
/// caller logs and drops the connection, per *Error handling*'s "no address to reply to" case.
pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
) -> std::io::Result<Option<Vec<u8>>> {
    let mut content_length: Option<usize> = None;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).await?;
        if read == 0 {
            return Ok(None); // Clean EOF before or between messages.
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break; // Blank line: end of headers.
        }
        if let Some(value) = trimmed.strip_prefix("Content-Length:") {
            let parsed = value.trim().parse::<usize>().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "malformed Content-Length")
            })?;
            content_length = Some(parsed);
        }
        // Any other header is ignored, matching LSP's own tolerance of unrecognised headers.
    }

    let Some(length) = content_length else {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "frame had no Content-Length header",
        ));
    };

    let mut body = vec![0_u8; length];
    tokio::io::AsyncReadExt::read_exact(reader, &mut body).await?;
    Ok(Some(body))
}

/// Serve the boundary protocol over `reader`/`writer`: every well-formed [`WireMessage::Request`]
/// is dispatched concurrently (a slow request never blocks a fast one queued behind it); every
/// [`WireMessage::Cancel`] is applied immediately; every event `bus` publishes is forwarded to the
/// peer. Returns once `reader` reaches a clean end of stream.
///
/// # Errors
///
/// An I/O failure reading or writing the stream.
pub async fn serve<R, W>(
    reader: R,
    writer: W,
    dispatcher: Arc<Dispatcher>,
    bus: Arc<EventBus>,
    max_frame_bytes: usize,
) -> std::io::Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let writer = Arc::new(AsyncMutex::new(writer));

    let event_writer = Arc::clone(&writer);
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
            let mut writer = event_writer.lock().await;
            if write_frame(&mut *writer, &bytes).await.is_err() {
                break;
            }
        }
    });

    let mut reader = BufReader::new(reader);
    let result = loop {
        match read_frame(&mut reader).await {
            Ok(None) => break Ok(()),
            Ok(Some(bytes)) => {
                let dispatcher = Arc::clone(&dispatcher);
                let writer = Arc::clone(&writer);
                tokio::spawn(async move {
                    handle_frame(&bytes, max_frame_bytes, &dispatcher, &writer).await;
                });
            }
            Err(error) => break Err(error),
        }
    };

    event_task.abort();
    result
}

async fn handle_frame<W: AsyncWrite + Unpin + Send>(
    bytes: &[u8],
    max_frame_bytes: usize,
    dispatcher: &Dispatcher,
    writer: &AsyncMutex<W>,
) {
    let message = match decode(bytes, max_frame_bytes) {
        Ok(message) => message,
        Err(error) => {
            tracing::warn!(%error, "dropped a malformed stdio frame");
            return;
        }
    };

    match message {
        WireMessage::Request(request) => {
            let response = dispatcher.dispatch(request).await;
            if let Ok(encoded) = encode(&WireMessage::Response(response), max_frame_bytes) {
                let mut writer = writer.lock().await;
                let _ = write_frame(&mut *writer, &encoded).await;
            }
        }
        WireMessage::Cancel(cancel) => dispatcher.cancel(cancel),
        WireMessage::Response(_) | WireMessage::Event(_) => {
            tracing::warn!("a stdio server received a Response/Event frame from its peer; ignored");
        }
    }
}

/// The default frame size limit for this transport.
pub const MAX_FRAME_BYTES: usize = DEFAULT_MAX_FRAME_BYTES;

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use serde_json::json;

    use super::*;
    use crate::envelope::{Outcome, Request, Response};

    #[tokio::test]
    async fn a_frame_round_trips_over_an_in_memory_duplex_pipe() {
        let (mut client, server) = tokio::io::duplex(4096);
        let (server_read, server_write) = tokio::io::split(server);

        let mut dispatcher = Dispatcher::new();
        dispatcher.register("echo", |params, _token| async move { Ok(params) });
        let dispatcher = Arc::new(dispatcher);
        let bus = Arc::new(EventBus::new(16));

        let serve_handle = tokio::spawn(serve(
            server_read,
            server_write,
            dispatcher,
            bus,
            MAX_FRAME_BYTES,
        ));

        let request = WireMessage::Request(Request::new("echo", json!({"hi": true})));
        let bytes = encode(&request, MAX_FRAME_BYTES).unwrap();
        write_frame(&mut client, &bytes).await.unwrap();

        let mut reader = BufReader::new(&mut client);
        let response_bytes = read_frame(&mut reader).await.unwrap().unwrap();
        let WireMessage::Response(response) = decode(&response_bytes, MAX_FRAME_BYTES).unwrap()
        else {
            panic!("expected a Response frame");
        };
        assert_eq!(response.outcome.into_std().unwrap(), json!({"hi": true}));

        drop(reader);
        drop(client);
        let _ = serve_handle.await;
    }

    #[tokio::test]
    async fn read_frame_returns_none_on_clean_eof() {
        let empty = tokio::io::empty();
        let mut reader = BufReader::new(empty);
        assert!(read_frame(&mut reader).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn read_frame_rejects_a_header_block_with_no_content_length() {
        let input = b"X-Nonsense: 1\r\n\r\n".to_vec();
        let mut reader = BufReader::new(std::io::Cursor::new(input));
        let error = read_frame(&mut reader).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn concurrent_requests_do_not_block_each_other() {
        let (mut client, server) = tokio::io::duplex(8192);
        let (server_read, server_write) = tokio::io::split(server);

        let mut dispatcher = Dispatcher::new();
        dispatcher.register("slow", |_params, _token| async move {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            Ok(json!("slow-done"))
        });
        dispatcher.register(
            "fast",
            |_params, _token| async move { Ok(json!("fast-done")) },
        );
        let dispatcher = Arc::new(dispatcher);
        let bus = Arc::new(EventBus::new(16));
        let serve_handle = tokio::spawn(serve(
            server_read,
            server_write,
            dispatcher,
            bus,
            MAX_FRAME_BYTES,
        ));

        for method in ["slow", "fast"] {
            let bytes = encode(
                &WireMessage::Request(Request::new(method, json!(null))),
                MAX_FRAME_BYTES,
            )
            .unwrap();
            write_frame(&mut client, &bytes).await.unwrap();
        }

        let mut reader = BufReader::new(&mut client);
        let first = decode(
            &read_frame(&mut reader).await.unwrap().unwrap(),
            MAX_FRAME_BYTES,
        )
        .unwrap();
        let WireMessage::Response(Response {
            outcome: Outcome::Ok { result },
            ..
        }) = first
        else {
            panic!("expected a successful response");
        };
        // "fast" finishes first even though "slow" was requested first, proving requests run
        // concurrently rather than queued behind one another.
        assert_eq!(result, json!("fast-done"));

        drop(reader);
        drop(client);
        let _ = serve_handle.await;
    }
}
