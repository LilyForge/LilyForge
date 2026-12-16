# `lilybridge`

> **Boundary layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented, with
> every product domain, and reliability-gated

Owns the wire protocol: request/response/event envelopes, correlation, a uniform error model, cancellation semantics, streaming and progress, versioning rules; the shared DTOs for every domain with JSON Schema generated from the Rust types and TypeScript generated and drift-checked in CI; transports; and a typed event bus with filtered subscriptions, backpressure and coalescing. It does not own domain logic: a DTO is a projection of a domain type, never a place where a decision is made.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`. The protocol itself is documented in
[docs/BRIDGE-PROTOCOL.md](../../docs/BRIDGE-PROTOCOL.md).

Build-session ownership is also explicit at this boundary: one active target identity owns one
queue id, task, cancellation token and process tree. Duplicate ordinary requests join the
`lilybuild` scheduler (including priority promotion); duplicate instrumented requests join the
existing direct build rather than spawning another LilyPond process. `build/cancel` reaches both
paths and teardown cancels every active token.

## API reference

```bash
cargo doc --package lilybridge --no-deps --open
```

## Performance

Measured with `cargo bench -p lilybridge --all-features`
(`crates/lilybridge/benches/lilybridge.rs`), against the bridge's performance targets.

**Machine**: Apple M3 Max, 16 cores, 64 GB, macOS 14.8.7, `cargo 1.94.0`. Warm crate registry, no
network access needed.

| Operation | Target | Measured |
|---|---|---|
| `Request`→`Response` round trip, stdio, small payload | < 5 ms | **11.9 µs** |
| `Request`→`Response` round trip, WebSocket, small payload | < 10 ms | **24.2 µs** |
| Schema generation (`cargo xtask gen-schema`), full DTO surface | < 1 s | **168 µs** |
| Event publish → subscriber delivery, uncontended | < 1 ms | **833 ns** |
| Dispatch loop alone (no transport) | not budgeted | **288 ns** |
| Coalescing under a burst of 1 000 same-topic events | bounded queue depth, measured, not gated | see below |

Every budgeted target is met by two to three orders of magnitude. The stdio figure uses an
in-memory duplex pipe rather than a real process's stdin/stdout, isolating this crate's own
framing and dispatch overhead — a real pipe or terminal driver adds its own cost on top, which is
why the target leaves such a wide margin. The WebSocket figure uses one already-open loopback TCP
connection, matching the stdio figure's own shape (see the benchmark's own doc comment for why a
fresh connection per iteration was tried and discarded: at criterion's sample counts it exhausts
the local ephemeral port range).

**The burst figure needs a caveat, stated rather than left implicit**: publishing 1 000 events
alternating between two topics into a 16-entry bounded queue, then draining it, measured
**22.4 ms** per iteration — but the queue itself only ever holds 16 items (by construction; see
`bus::SubscriberQueue::push`), so almost all of that time is the benchmark's own drain loop
polling with a 20 ms `tokio::time::timeout` after the queue empties, not real work inside the
event bus. The 1 000 publishes themselves, and the bounded, coalesced delivery of what survives
them, are what `bus::tests::a_burst_exceeding_capacity_is_delivered_coalesced_in_order_with_an_elision_marker`
proves correct; this benchmark's number is recorded honestly as "mostly measuring its own drain
timeout" rather than presented as a throughput figure it is not.
