# `lilyls-server`: the transport, the worker pool, and testing over the real wire

`lilyls` (the previous page) is transport-agnostic on purpose; this binary is the transport —
`Content-Length`-framed JSON-RPC over stdio, real `initialize`/`shutdown`/`exit` lifecycle, real
`$/cancelRequest`. If you are adding a new LSP method's dispatch wiring, fixing a transport-level
bug, or writing a test that needs to prove something works over the *real* wire rather than through
the fake-client harness, this is the crate.

---

## Shape: one main thread, one worker pool, one `RwLock`

`docs/DEPENDENCIES.md` §3.20 has the dependency reasoning (why `lsp-server`, why no async
runtime); this section is the shape that decision produces, in `src/dispatch.rs`:

- **The main thread** owns the connection's channels, negotiates `initialize`, applies every
  document-sync *notification* (`didOpen`/`didChange`/`didClose`) directly — never through the
  worker pool, because sync must stay strictly ordered — publishes diagnostics after each one, and
  tracks in-flight requests for cancellation.
- **The worker pool** — `worker_count()` threads (available parallelism, floored at 1, matching
  `lilybuild::scheduler`'s own default) reading from one unbounded `crossbeam_channel` — services
  every LSP *request*. Every request is a `&self` query method on `LanguageServer`; only a
  notification ever needs `&mut self`. The queue is unbounded, not the thread count, on purpose: a
  bounded queue would make the main thread's own send block under load, which is exactly the "a
  slow completion blocks diagnostics" failure this whole design exists to avoid.
- **`Arc<RwLock<LanguageServer>>`**, not a single `Mutex`. `LanguageServer: Send + Sync` (asserted
  directly in `lilyls`'s own test suite — see its `sync_send_check` module) lets every worker take
  a *read* lock to run a query concurrently with every other in-flight query and with the main
  thread's own diagnostics-publishing reads; only a document-sync notification takes the brief
  *write* lock a mutation needs.

This is the same architecture `rust-analyzer` itself uses, for the same reason: a thread pool over
synchronous code, not `async`, is the right tool when the actual concurrency need is "run several
independent read-only queries at once without blocking on the slowest one."

## Two real bugs this shape's own testing found

Both were caught by testing against the *actual compiled binary* over its *actual stdio transport* —
the reason `tests/support/Client` exists as a hand-rolled real JSON-RPC client rather than a mock,
and the reason the emphasis on "no panics, ever" and on empirical verification over assumption is
not decoration.

**The writer thread never exited.** `lsp-server`'s writer thread loops
`writer_receiver.into_iter()` until *every* clone of the sender is dropped — including the one
still held by `Connection` itself, not just the ones handed out to callers. An early version of
`run()` cloned `connection.sender` for use everywhere but never dropped `connection` before calling
`io_threads.join()`, so the join hung forever on a clean `shutdown`/`exit` sequence. Fixed by
`drop(connection)` explicitly, after extracting everything needed from it, before the join.
Verified with two real subprocess scripts (clean shutdown-then-exit, and closed-stdin-without-an-
explicit-exit), not by reasoning about the fix in the abstract.

**A malformed request's error response carried the wrong `RequestId`.** `lsp_server::ExtractError`
does not carry the original request back on a `JsonError` — the request was already partially
consumed extracting it. An early version built the error response with a placeholder ID. Fixed by
capturing `request.id.clone()` *before* calling `.extract()`. `tests/smoke.rs`'s
`an_unknown_method_is_answered_with_an_error_not_a_crash` is the regression test.

## Testing: two layers, deliberately not one

`lilyls`'s own suite (previous page) never touches a process. This crate's tests do, and split into
two purposes:

- **`tests/smoke.rs`** — the server's contract: the real binary answers `initialize` with the
  capabilities it actually implements, handles a real open-edit-query sequence, answers an unknown
  method with a JSON-RPC error rather than crashing, and shuts down cleanly. Fast, and run on every
  `cargo test`.
- **`tests/conformance.rs`** — the end-to-end scenario-and-latency harness: the full
  open→edit→diagnose→complete→hover→navigate→format→rename→close scenario, run repeatedly per
  `large/` corpus fixture, over the real transport, with p50/p90/p99 latency recorded. Slower (tens
  of seconds — spawning three long-lived server processes and running twenty full scenarios through
  each), and its own module doc explains the two judgment calls worth knowing before touching it:
  why the three `large/` fixtures get a synthetic definition/reference prepended (they have no named
  variables of their own to navigate to or rename), and why it's one process per fixture rather than
  one process for the whole run (so a cold-start cost never contaminates a reported sample). The
  baseline from a real run is recorded in `crates/lilyls/README.md`'s own Performance section.

Both share `tests/support/Client` — a driver that speaks real `Content-Length` framing over a
spawned child process's real stdio, built once and reused rather than each test file rolling its
own subprocess plumbing.

## Where the rest of the language server lives

This binary's own job is transport; almost everything it dispatches to is `lilyls`'s own surface,
documented on the previous page and in `docs/LSP-EXTENSIONS.md` (the `lilyforge/*` custom-request
namespace) and `docs/EDITORS.md` (the five reference editor configurations, and how each was
actually tested against this binary rather than written from memory).
