# ADR-0004 — All domain logic lives in Rust

**Status**: Accepted

## Context

LilyForge has three applications — a desktop IDE, a standalone language server and a headless CLI —
and intends to be usable by frontends nobody at LilyForge has written. Any behaviour that lives in
one client is unavailable to the others, and behaviour duplicated across clients diverges.

The pressure to put logic in the frontend is constant and reasonable-sounding. It is faster to
compute an overlay rectangle in TypeScript than to round-trip to Rust. It is easier to decide
locally whether a property differs from its default. Each such decision is individually defensible
and collectively fatal: the well-known end state is a project where, a year in, the important
behaviour is in the GUI and cannot be extracted.

The temptation is sharpest exactly where this project's value lies. Geometry overlays, grob
selection and property classification all *look* like presentation concerns and are all in fact
domain logic.

## Decision

**All domain logic lives in Rust crates. The GUI is a coordinator that renders state and dispatches
intent; it makes no decisions.**

The line is drawn as follows. **Formatting a value for display is permitted** — choosing decimal
places, localising a label, picking an icon. **Deciding anything is not** — computing geometry,
classifying a property as default or modified, resolving which override wins, constructing
LilyPond source, hit-testing, ordering diagnostics by relevance.

Two concrete applications of the rule, both in the places where it is hardest to hold:

- `groblens` sends the frontend
  **[overlay primitives](../GLOSSARY.md#overlay-primitive-lilyforge-term)** with coordinates
  already converted to the preview's coordinate space. The frontend draws what it is given. It
  does not know what a [staff space](../GLOSSARY.md#staff-space) is.
- The Override Generator produces complete LilyPond source text in `grobtrace`. The frontend shows
  a diff and asks for confirmation. It never assembles an `\override` from parts.

**The enforcement mechanism is `apps/lilyforge-cli`.** Every feature extends the
CLI with subcommands exposing its functionality headlessly. A feature reachable in the
IDE but not from the CLI is proof that logic has leaked, and is a defect to be fixed rather than a
gap to be documented.

## Alternatives considered

**A conventional thick client.** Put logic where it is most convenient, typically the frontend,
and treat the backend as a data source. This is the mainstream approach and it is genuinely
faster to start with. Rejected because it makes the CLI impossible, makes the language server a
second implementation, and makes headless testing of the project's distinctive features
unachievable. It also forecloses alternative frontends permanently.

**Split by convenience, with a documented list of exceptions.** Logic in Rust except where a round
trip is too slow. Rejected because "too slow" is unfalsifiable before measurement and the exception
list only ever grows. In practice the exceptions become the architecture.

**Logic in Rust, but compiled to WebAssembly and run in the frontend.** Keeps one implementation
while removing round-trip latency, and is not unreasonable. Rejected for now on complexity grounds:
it means a second build target for every crate, a second set of platform behaviours to test, and
duplicated state between the WASM instance and the native backend. It remains available later as a
performance measure for specific hot paths, and would need an RFC and a measurement.

**Thin frontend enforced by review alone**, without the CLI. Rejected: review catches what
reviewers notice, and this is precisely the kind of drift that individual patches make look
harmless.

## Consequences

**Positive.**

- Every feature is testable headlessly, in CI, without a display server or a webview.
- The GUI is replaceable, and third-party frontends are possible rather than theoretical.
- One implementation of each behaviour, so the IDE and the language server cannot disagree.
- Domain logic gets Rust's type system, exhaustive matching and property testing rather than
  TypeScript's.
- The rule is objectively checkable — the CLI either exposes the feature or it does not — which
  makes it survivable in review.

**Negative.**

- **More boundary-crossing traffic.** Interactions that would be a local function call become a
  round trip. Hover, hit-testing and overlay updates during a zoom gesture are all latency-
  sensitive and all cross the boundary, so the protocol must support coalescing and the budgets
  must be measured.
- **DTO maintenance is permanent overhead.** Every domain type exposed to the frontend needs a DTO,
  a schema and generated TypeScript, kept in step forever
  ([ADR-0008](0008-lilybridge-boundary.md)).
- **Some UI work is genuinely awkward.** Optimistic updates, drag feedback and hover states want a
  local model of what is being manipulated. Doing this without local decisions requires the
  backend to supply enough precomputed state, which is more work than computing it locally would
  have been.
- **Slower to build a screen.** A frontend engineer cannot add a small computed field without also
  touching Rust and the protocol. This friction is the point, but it is still friction, and it will
  be felt on every UI feature.
- **The CLI must be maintained as a real product**, not an afterthought, including its `--json`
  output shapes and exit codes.

## References

- [VISION.md](../VISION.md) §3.2 — the principle this ADR implements.
- [ARCHITECTURE.md](../ARCHITECTURE.md) §3.11, §3.13.
- [ADR-0008](0008-lilybridge-boundary.md) — the boundary this decision creates traffic across.
- [CONVENTIONS.md](../CONVENTIONS.md) — the TypeScript rules that encode it.
- `lilytool` — the CLI and the permanent extension requirement.
