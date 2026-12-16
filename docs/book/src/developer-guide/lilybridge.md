# `lilybridge`: the boundary, and adding a DTO domain

`lilybridge` is the one crate every Rust↔TypeScript byte crosses
([ADR-0008](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0008-lilybridge-boundary.md)): the
envelope, the DTOs, generated JSON Schema, three transports, and a typed event bus.
`docs/BRIDGE-PROTOCOL.md` documents the wire protocol itself; this page is for working on the crate
that implements it — in particular, for the day something needs one more domain. `grob`, `geometry`
and `trace` were added over `groblens` and `grobtrace` exactly that way, with no change to the
envelope, the dispatcher or the bus.

---

## The shape of the crate

```text
envelope.rs   Request/Response/Event, CorrelationId, BridgeError, ProtocolVersion
dto/          One module per domain: project, build, diagnostic, settings, pointclick,
              grob, geometry, trace, metadata
schema.rs     Collects every DTO's schemars-generated JSON Schema
transport/    stdio, websocket, tauri (feature-gated) — adapters over dispatch.rs
dispatch.rs   The one shared Dispatcher every transport calls through
bus.rs        EventBus: filtered subscriptions, backpressure, coalescing, heartbeat
version.rs    negotiate() and the backward-compatibility diff()
```

Two patterns, both legitimate. `diagnostic` and `settings` reuse `lilycore`'s own
`schema`-feature-gated types directly, because those types were designed for cross-boundary use.
The rest — `project`, `build`, `pointclick`, `grob`, `geometry`, `trace`, `metadata` — are full
mirrors with an explicit `project()`/`From` conversion, because their backing crates do not derive
`JsonSchema` on their own domain types. Which pattern applies to a new domain depends on whether
its backing crate already carries a `schema` feature.

**Every DTO is a projection, never a decision.** A domain module converts and renames; it does not
compute geometry, rank a hit-test result, assemble an `\override` from parts or decide what a
provenance chain means. That rule is what makes the frontend's "presentation only" charter
enforceable — see [Click → provenance → override](click-to-provenance.md) for it applied end to
end.

## Adding a DTO domain, step by step

The grob tools did this three times over:

1. **Add a module** under `crates/lilybridge/src/dto/`, with one or more `#[derive(Serialize,
   Deserialize, JsonSchema)]` types and a documented `project()`/`From` conversion from the real
   domain type. Follow the conventions every existing DTO already follows: `#[serde(rename_all =
   "kebab-case")]`, `#[serde(skip_serializing_if = "Option::is_none")]` for absence, paths as
   normalised strings or `file://` URIs, never a raw internal identifier.
2. **Register it** in `crates/lilybridge/src/dto/mod.rs` and in `crates/lilybridge/src/schema.rs`'s
   `all_schemas()`.
3. **Add the dependency line** in `crates/lilybridge/Cargo.toml` for whichever crate the domain
   projects, and check it with `cargo xtask check-layers` — a `services`-rank crate needs no policy
   change, since the rank rule already permits `boundary` depending on `services`, which is exactly
   how `groblens` and `grobtrace` arrived.
4. **Regenerate**: `cargo xtask gen-schema && cargo xtask gen-ts`, and commit both the new
   `schemas/*.json` file and the new `packages/lilybridge-client/src/generated/*.ts` file, plus a
   namespaced re-export in `packages/lilybridge-client/src/index.ts` (see that file's own comment
   for why a flat `export *` does not work once more than one schema is involved).
5. **Update `docs/BRIDGE-PROTOCOL.md`**'s domain table and this crate's own `lib.rs` charter.

Nothing about the envelope, the transports, the event bus or version negotiation changes: they are
generic over a DTO payload, never specialised per domain. That was the whole point of the fictitious
domain below, and the grob tools confirmed it against three real domains at once.

## The fictitious fifth domain, and what happened to it

The bridge was first built against a throwaway domain — one `WaypointDto` behind an off-by-default
Cargo feature, with a test that generated its schema, ran the real Node pipeline against it in a
scratch directory, and asserted the produced TypeScript actually described it. Its only purpose was
to prove the seam worked end to end for a shape that did not exist when the pipeline was written.

**It was deleted**, as its own documentation instructed, once `grob`/`geometry`/`trace` exercised
the same seam for real — and they exercised it exactly as predicted: new modules, new dependency
lines, a schema regeneration, nothing else. That is the useful part of the story to carry forward: a
scaffold with a written expiry condition, honoured.

## The Tauri feature's cost

`tauri-ipc` is optional and off by default specifically so `cargo build --workspace` never needs
Node or resolves `tauri`'s Linux windowing backend. `cargo deny check`'s `[graph] all-features =
true` means the CI gate *does* evaluate it regardless — `docs/DEPENDENCIES.md` §3.22 records
exactly what that costs and why it was accepted rather than deferred. Read that section before
touching `transport/tauri.rs` or `Cargo.toml`'s `tauri` entry.

## Testing this crate

- `cargo test -p lilybridge --all-features` — unit tests beside every module, plus
  `tests/round_trip.rs` (the same request/response/event sequence over stdio and WebSocket),
  `tests/compatibility.rs` (the archived `schemas/v1/` snapshot against the current schemas), and
  `tests/dependency_graph.rs`, which asserts against the *resolved* graph rather than merely
  stating: that `groblens` and `grobtrace` **are** dependencies (the same file once enforced their
  absence, and the assertion was inverted rather than deleted), and that `tauri` is resolved only
  when `tauri-ipc` is explicitly enabled.
- `cd packages/lilybridge-client && npm install && npm run generate && npm run typecheck` — the
  Node half by hand, for anyone changing `scripts/generate.mjs` or a schema's shape.
