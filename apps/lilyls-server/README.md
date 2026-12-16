# `lilyls-server`

> **Applications layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

A standalone LilyPond language server: wraps the transport-agnostic `lilyls` library over a real
stdio LSP 3.17 connection, plus reference configurations for third-party editors under
[`examples/editors/`](../../examples/editors/). It does not own any feature: if a capability
exists here and not in the `lilyls` library, it is in the wrong place — see
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §3.12.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`.

## Running it

```bash
cargo run --release -p lilyls-server -- --log-file /path/to/lilyls.log --log-level info
```

The process speaks `Content-Length`-framed JSON-RPC on stdin/stdout, exactly like every other LSP
server; connect it to an editor rather than a terminal (see `examples/editors/` for five reference
configurations). Standard error carries only the startup banner and fatal errors; routine logging
goes to `--log-file` (daily-rotating), never to stdout, which would corrupt the protocol stream.

## Architecture

A synchronous, thread-and-channel transport (`lsp-server`), not `tokio` — see
[docs/DEPENDENCIES.md](../../docs/DEPENDENCIES.md) §3.20 for the justification, which follows
`docs/ARCHITECTURE.md` §8's rule that CPU-bound work never runs on an async executor. Concretely:

- The **main thread** owns the connection, negotiates `initialize`, applies every document-sync
  notification directly (never through the pool — sync must stay strictly ordered), publishes
  diagnostics after each one, and tracks in-flight requests for `$/cancelRequest`.
- A **bounded worker pool** (`std::thread::available_parallelism()`, floored at 1) services every
  LSP request — every one of them is a `&self` query method on `LanguageServer` — reading from one
  unbounded task queue, so a slow request never blocks the main thread from staying responsive to
  new notifications and cancellations.
- `Arc<RwLock<LanguageServer>>`: `LanguageServer: Send + Sync` (asserted directly in `lilyls`'s own
  test suite) lets every worker take a **read** lock to run a query concurrently with every other
  in-flight query; only a document-sync notification takes the brief **write** lock a mutation
  needs.

`workspace/executeCommand`'s one registered command, `lilyforge.convertLy`, is the one place this
binary does real work beyond dispatch: `lilyls` itself has no toolchain resolution and no
process-spawning capability, so discovering `convert-ly` (via `lilytool::ToolchainRegistry`) and
running it (via `lilybuild::apply_conversion`) happens here.

## Testing

`tests/smoke.rs` runs the real compiled binary as a subprocess over its actual stdio, using a
minimal hand-rolled LSP client (`tests/support/`) — not `lilyls`'s own fake-client harness, which
only ever exercises the library. `tests/conformance.rs` is the fuller scenario-and-latency harness;
see its own module documentation.

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilyls-server --no-deps --open
```
