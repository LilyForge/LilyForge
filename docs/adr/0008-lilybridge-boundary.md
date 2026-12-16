# ADR-0008 — One versioned protocol crate at the Rust/TypeScript boundary

**Status**: Accepted

## Context

[ADR-0004](0004-logic-in-rust.md) puts all domain logic in Rust, which makes the Rust/TypeScript
boundary a high-traffic interface rather than an occasional one. Every diagnostic, every grob, every
overlay primitive, every provenance chain crosses it.

Two failure modes are well known and both are expensive. The first is **type drift**: a Rust struct
gains a field, the hand-written TypeScript interface does not, and the mismatch surfaces as
`undefined` at runtime in a code path nobody exercised. The second is **boundary sprawl**: commands
accumulate one at a time, each with its own ad-hoc shape, until nobody can enumerate the interface
and no alternative client can be written against it.

LilyForge additionally intends the boundary to be a **public extension point**
([ARCHITECTURE.md](../ARCHITECTURE.md) §10) — alternative frontends over stdio or WebSocket — which
requires a specified protocol rather than an implementation detail.

## Decision

**All Rust↔TypeScript communication goes through one crate, `lilybridge`, which owns a versioned,
schema-generated protocol.**

Concretely:

- `lilybridge` defines the **envelope** — request, response, event — with correlation identifiers,
  a uniform error model, cancellation semantics, and streaming with progress.
- It defines the **DTOs** for every domain: project, build, diagnostic, grob, geometry, trace,
  settings.
- **JSON Schema is generated from the Rust types**, and **TypeScript is generated from the schema**.
  Neither is written by hand.
- **CI fails on drift.** Regenerating the TypeScript must produce no diff. A Rust type change with
  no corresponding regeneration does not merge.
- **Transports are adapters**, not variants of the protocol: Tauri IPC, stdio, optional WebSocket.
  The same envelope crosses all three.
- **Version negotiation happens at handshake**, with a compatibility suite run against archived
  historical schemas.
- **Direct `invoke()` calls are forbidden** outside the generated transport layer
  ([CONVENTIONS.md](../CONVENTIONS.md)).

`lilybridge` contains no domain logic. A DTO is a projection of a domain type; if a decision is
being made while building one, it belongs upstream.

## Alternatives considered

**Ad-hoc Tauri commands.** The path of least resistance: add `#[tauri::command]` where needed and
call `invoke()` from the frontend. Rejected because it produces exactly the sprawl described above,
gives no schema and therefore no drift detection, ties the protocol to Tauri so no non-Tauri client
is possible, and has no coherent story for cancellation, progress or event ordering. Every one of
those becomes a per-command decision.

**Serde types serialised directly, shared by convention.** Better, in that shapes are consistent.
Rejected because it exposes internal domain types across a public boundary, so any internal
refactor is a breaking protocol change; because it still requires hand-written TypeScript with no
drift check; and because it offers no versioning story.

**gRPC with protobuf.** Mature, strongly typed, excellent code generation in both languages, and
solves versioning properly. Genuinely the strongest alternative. Rejected on fit: it needs an HTTP/2
transport where Tauri gives us a direct IPC channel, adds `protoc` and a substantial dependency tree
to the build, and browser-side gRPC requires a proxy layer. The wins — generation and versioning —
are obtainable from JSON Schema at much lower cost for a local desktop boundary.

**TypeScript generated from Rust with no intermediate schema** (for example `ts-rs`). Simpler
pipeline and no schema artifact. Rejected because the schema is itself a deliverable: it documents
the protocol for third-party clients in a language-neutral form, and it is what the historical
compatibility suite compares against.

## Consequences

**Positive.**

- Type drift is caught in CI rather than at runtime in a user's session.
- The protocol is documented by construction, in `docs/BRIDGE-PROTOCOL.md` and `schemas/*.json`.
- Third-party clients become genuinely possible, since the protocol is transport-independent and
  specified.
- Cancellation, progress, error shape and event ordering are decided once for the whole boundary
  instead of per command.
- The frontend cannot reach into the backend informally, which is the mechanical enforcement of
  [ADR-0004](0004-logic-in-rust.md).

**Negative.**

- **A code-generation step in the build**, which must run in CI, must be reproducible across
  platforms, and adds a failure mode where generated output is stale or non-deterministic. Whether
  generated TypeScript is committed or built is a real decision with real annoyance either way.
- **DTO maintenance is permanent.** Every domain type exposed to the frontend needs a DTO and a
  conversion, and the two drift in *meaning* even when they do not drift in shape. This is ongoing
  work on every feature prompt.
- **Indirection costs velocity.** Adding one field to one panel means touching a Rust type, a DTO,
  a schema, generated TypeScript and a component. Contributors will feel this on every UI change.
- **Versioning discipline is now mandatory.** Once third parties consume the protocol, changing it
  requires deprecation periods and compatibility tests — a maintenance obligation we are choosing
  to take on before anyone has asked for it.
- **JSON serialisation overhead** on high-frequency traffic. Log streaming, overlay updates during
  a zoom gesture and hover requests all cross this boundary; coalescing and backpressure are
  required in the design rather than added later, and binary payloads such as SVG need a path that
  is not JSON.

## References

- [ADR-0004](0004-logic-in-rust.md) — the decision that makes this boundary hot.
- [ARCHITECTURE.md](../ARCHITECTURE.md) §3.10, §10.
- [CONVENTIONS.md](../CONVENTIONS.md) — the TypeScript rules.
- `lilybridge`, `docs/BRIDGE-PROTOCOL.md`, `schemas/*.json` (forthcoming).
