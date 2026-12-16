# `@lilyforge/lilybridge-client`

> **Generated TypeScript client** for the [`lilybridge`](../../crates/lilybridge/README.md) protocol
> · **Status**: implemented, and reliability-gated

The TypeScript half of [ADR-0008](../../docs/adr/0008-lilybridge-boundary.md): one JSON Schema
document per DTO domain, compiled into `src/generated/*.ts` by
[`json-schema-to-typescript`](https://www.npmjs.com/package/json-schema-to-typescript), plus a
small hand-written envelope (`src/envelope.ts`) and client (`src/client.ts`) for the parts a JSON
Schema cannot describe — the envelope is generic over its payload.

Outside the Cargo workspace, like `apps/lilyforge` (`docs/ARCHITECTURE.md` §3.11): building the
Rust workspace never requires Node, and this package is the one place that changes.

## Layout

```text
scripts/generate.mjs   schemas/*.json -> src/generated/*.ts (cargo xtask gen-ts drives this)
src/generated/*.ts     Committed, one file per domain — see src/index.ts for why they are not
                        re-exported with a flat `export *`
src/envelope.ts         Hand-written: Request<P>/Response<R>/Event<P>/Outcome<R>/WireMessage
src/client.ts            BridgeClient — request/response correlation, cancellation, event
                          subscription, timeout and disconnect teardown, transport-agnostic (feed
                          it decoded frames; it does not open a socket itself)
src/index.ts              The public surface: one namespaced export per DTO domain, plus the
                           envelope and client
```

## Regenerating

```bash
cargo xtask gen-schema   # crates/lilybridge/schemas/*.json, from the Rust DTOs
cargo xtask gen-ts       # this package's src/generated/*.ts, from those schemas
```

or, from this directory, `npm install && npm run generate`. CI's `schema-drift` job (the one job
in `.github/workflows/ci.yml` that installs Node — see
[docs/DEPENDENCIES.md](../../docs/DEPENDENCIES.md) §3.23) fails if regenerating either step
produces a diff against what is committed.

`npm run typecheck` runs `tsc --noEmit` in `strict` mode with `noUncheckedIndexedAccess` — the rules
[docs/CONVENTIONS.md](../../docs/CONVENTIONS.md) §2 states for all TypeScript.

## Using the client

```ts
import { BridgeClient, build, project } from '@lilyforge/lilybridge-client';

const client = new BridgeClient({ send: (frame) => socket.send(frame) });
socket.onmessage = (event) => client.receive(event.data);

const outcome = await client.request<unknown, build.BuildOutcomeDto>('build/run', {
  'project-root': '/path/to/score',
});
```

`docs/CONVENTIONS.md` §2's rule — "all backend communication goes through the generated `lilybridge`
client; direct `invoke()` calls are forbidden outside the generated transport layer" — applies to
`apps/lilyforge`, the first consumer of this package. This package *is* that transport layer.
