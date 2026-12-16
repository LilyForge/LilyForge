// SPDX-License-Identifier: MIT OR Apache-2.0

//! Benchmarks against the bridge's performance targets: request/ response round trip per transport
//! (mocked I/O, isolating this crate's own overhead from a real socket's), schema generation, and
//! event-bus publish/subscribe under load. Measured numbers, with the machine they were measured
//! on, are recorded in `crates/lilybridge/README.md` — this file produces them, per
//! `docs/CONVENTIONS.md` §8's rule against claiming an unmeasured performance property.

// `docs/CONVENTIONS.md` §10.2(1): a file under `benches/` is its own crate containing nothing
// shipped, so the test carve-out is written as a crate-level attribute here.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use serde_json::json;
use tokio::io::BufReader;
use tokio::runtime::Runtime;

use lilybridge::bus::{EventBus, TopicFilter};
use lilybridge::dispatch::Dispatcher;
use lilybridge::envelope::Request;
use lilybridge::transport::stdio::{read_frame, write_frame, MAX_FRAME_BYTES};
use lilybridge::transport::websocket;
use lilybridge::transport::{encode, WireMessage};

fn runtime() -> Runtime {
    Runtime::new().expect("a current-thread runtime")
}

fn echo_dispatcher() -> Arc<Dispatcher> {
    let mut dispatcher = Dispatcher::new();
    dispatcher.register("echo", |params, _token| async move { Ok(params) });
    Arc::new(dispatcher)
}

/// The dispatch loop's own overhead, with no transport at all — the floor every transport's own
/// number sits above.
fn bench_dispatch(c: &mut Criterion) {
    let rt = runtime();
    let dispatcher = echo_dispatcher();

    c.bench_function("dispatch/echo, no transport", |b| {
        b.to_async(&rt).iter_batched(
            || Request::new("echo", json!({"n": 1})),
            |request| {
                let dispatcher = Arc::clone(&dispatcher);
                async move { std::hint::black_box(dispatcher.dispatch(request).await) }
            },
            BatchSize::SmallInput,
        );
    });
}

/// Request -> Response round trip over stdio, backed by an in-memory duplex pipe rather than a
/// real process's stdin/stdout — isolating this crate's framing and dispatch overhead from
/// whatever a real pipe or terminal driver costs on top.
fn bench_stdio_round_trip(c: &mut Criterion) {
    let rt = runtime();

    c.bench_function("round-trip/stdio, small payload", |b| {
        b.to_async(&rt).iter_batched(
            || {
                let (client, server) = tokio::io::duplex(1 << 16);
                let (server_read, server_write) = tokio::io::split(server);
                let dispatcher = echo_dispatcher();
                let bus = Arc::new(EventBus::new(4));
                let handle = tokio::spawn(lilybridge::transport::stdio::serve(
                    server_read,
                    server_write,
                    dispatcher,
                    bus,
                    MAX_FRAME_BYTES,
                ));
                (client, handle)
            },
            |(client, handle)| async move {
                let (client_read, mut client_write) = tokio::io::split(client);
                let mut reader = BufReader::new(client_read);

                let bytes = encode(
                    &WireMessage::Request(Request::new("echo", json!({"n": 1}))),
                    MAX_FRAME_BYTES,
                )
                .expect("encodes");
                write_frame(&mut client_write, &bytes)
                    .await
                    .expect("writes");
                let response = read_frame(&mut reader).await.expect("reads").expect("some");
                std::hint::black_box(response);

                drop(reader);
                drop(client_write);
                handle.abort();
            },
            BatchSize::SmallInput,
        );
    });
}

/// The same round trip over a real loopback TCP WebSocket connection, already open — matching
/// the stdio benchmark's own shape (a reused pipe, not a fresh one per iteration). A fresh
/// connection per iteration was tried first and discarded: at the sample counts criterion wants,
/// it opens tens of thousands of connections in seconds and reliably exhausts the ephemeral port
/// range (`EADDRNOTAVAIL`) — a real limit of the *benchmark*, not of this crate, and not what
/// "Request→Response round trip, WebSocket, small payload" is asking to measure anyway.
///
/// The server (one accept loop) and the one client connection are both established via a single
/// `block_on` made *before* any `to_async` benchmarking begins — a second, nested `block_on` from
/// inside criterion's own runtime entry panics.
fn bench_websocket_round_trip(c: &mut Criterion) {
    let rt = runtime();
    let client = rt.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("binds");
        let addr = listener.local_addr().expect("has an address");
        tokio::spawn(async move {
            let Ok((stream, _peer)) = listener.accept().await else {
                return;
            };
            let dispatcher = echo_dispatcher();
            let bus = Arc::new(EventBus::new(4));
            if let Ok(ws) = tokio_tungstenite::accept_async(stream).await {
                websocket::serve(ws, dispatcher, bus, websocket::MAX_FRAME_BYTES).await;
            }
        });
        websocket::connect(&format!("ws://{addr}"))
            .await
            .expect("connects")
    });
    let client = tokio::sync::Mutex::new(client);

    c.bench_function("round-trip/websocket, small payload", |b| {
        b.to_async(&rt).iter(|| async {
            use futures_util::{SinkExt, StreamExt};
            use tokio_tungstenite::tungstenite::Message;

            let mut client = client.lock().await;
            let bytes = encode(
                &WireMessage::Request(Request::new("echo", json!({"n": 1}))),
                websocket::MAX_FRAME_BYTES,
            )
            .expect("encodes");
            client
                .send(Message::Text(
                    String::from_utf8(bytes).expect("utf8").into(),
                ))
                .await
                .expect("sends");
            let reply = client.next().await.expect("has a reply").expect("ok");
            std::hint::black_box(reply);
        });
    });
}

/// `cargo xtask gen-schema`'s own mechanism, over the whole DTO surface this crate canonicalises
/// today.
fn bench_schema_generation(c: &mut Criterion) {
    c.bench_function("schema-generation/full DTO surface", |b| {
        b.iter(|| std::hint::black_box(lilybridge::schema::all_schemas()));
    });
}

/// Event publish -> subscriber delivery, one subscriber, uncontended.
fn bench_event_publish(c: &mut Criterion) {
    let rt = runtime();

    c.bench_function("event-bus/publish-to-delivery, uncontended", |b| {
        b.to_async(&rt).iter_batched(
            || {
                let bus = EventBus::new(16);
                let stream = bus.subscribe(TopicFilter::exact("t"));
                (bus, stream)
            },
            |(bus, mut stream)| async move {
                bus.publish("t", json!({"n": 1}));
                std::hint::black_box(stream.recv().await);
            },
            BatchSize::SmallInput,
        );
    });
}

/// Coalescing under a burst of 1 000 same-topic events. Measured, not gated: the number recorded is
/// queue depth reached, read from `crates/lilybridge/README.md`'s own account of this run, not
/// asserted here.
fn bench_coalescing_burst(c: &mut Criterion) {
    let rt = runtime();

    c.bench_function("event-bus/1000-event burst, bounded queue", |b| {
        b.to_async(&rt).iter_batched(
            || {
                let bus = EventBus::new(16);
                let stream = bus.subscribe_with_capacity(TopicFilter::prefix("burst"), 16);
                (bus, stream)
            },
            |(bus, mut stream)| async move {
                for i in 0..1000u32 {
                    bus.publish(&format!("burst/{}", i % 2), i);
                }
                let mut delivered = 0;
                while tokio::time::timeout(std::time::Duration::from_millis(20), stream.recv())
                    .await
                    .unwrap_or_default()
                    .is_some()
                {
                    delivered += 1;
                }
                std::hint::black_box(delivered)
            },
            BatchSize::SmallInput,
        );
    });
}

criterion_group!(
    benches,
    bench_dispatch,
    bench_stdio_round_trip,
    bench_websocket_round_trip,
    bench_schema_generation,
    bench_event_publish,
    bench_coalescing_burst,
);
criterion_main!(benches);
