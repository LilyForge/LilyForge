# LSP extensions: the `lilyforge/*` namespace

`lilyls` implements standard LSP 3.17 for everything a generic client already understands —
diagnostics, completion, hover, navigation, semantic tokens, formatting, code actions, rename,
folding/selection ranges, document links, inlay hints, signature help. This document is about the
three methods that are not standard LSP: `lilyforge/buildStatus`, `lilyforge/pointAndClick`, and
`lilyforge/grob/query`. Implemented in `crates/lilyls/src/extensions/`; consult that module's own
rustdoc for the full field-level reference, since this document is the wire contract, not a mirror
of it that can drift.

## The degradation contract

`docs/ARCHITECTURE.md` §10 states it, and it is worth restating here because it is the reason this
namespace exists as custom *requests* rather than as changes to a standard method's shape: **a
generic LSP client that never sends a `lilyforge/*` request sees a fully conforming language
server and nothing else.** No standard response gains a new, undocumented field to carry this
data; no standard notification changes shape. `crates/lilyls/tests/lilyforge_extensions.rs` proves
this directly — it runs every standard scenario (open, edit, diagnose, complete, hover, navigate,
format, rename) through a client that never touches this module at all, and asserts nothing about
those responses differs from a build with the extensions absent.

## Versioning

Every real extension's response carries `"version": 1` (`EXTENSIONS_VERSION`,
`crates/lilyls/src/extensions/mod.rs`) — a client that only understands version `1`'s shape can
detect a future, incompatible response rather than silently misinterpreting a new field as absent
data. There is one version constant for the whole namespace, not one per method: the three methods
are versioned together because a client adopting one typically adopts all three at once (they are
one editor-integration feature, "richer LilyPond tooling than plain LSP offers," not three
independent ones).

## Why `lilyls` pushes state in, rather than pulling it

`lilyforge/buildStatus` and `lilyforge/pointAndClick` both answer from state `lilyls` was **told**,
not state it went and computed. Concretely: `LanguageServer::record_build_status` and
`LanguageServer::record_source_map` are `&mut self` methods a driver calls to hand `lilyls` a
result; `build_status`/`point_and_click` are `&self` methods that only ever read what was last
recorded. This is not an accident of implementation order — `lilybuild::Scheduler` is `tokio`-based
and `docs/ARCHITECTURE.md` §8 forbids an async executor inside `lilyls` itself, so `LanguageServer`
structurally cannot own a `Scheduler` and go build something on demand. `apps/lilyls-server` is the
driver that owns a `Scheduler`, runs builds, and pushes the outcome in; a future desktop app
(`lilybridge`) could just as well be the one pushing, over its own transport, with the same `lilyls`
API underneath. **`apps/lilyls-server` does not call either `record_*` method itself** — no build
orchestration is wired into the stdio binary — so `lilyforge/buildStatus` and
`lilyforge/pointAndClick` are real, tested, and reachable, but answer their honest
empty/not-yet-recorded shape against `lilyls-server` until a `Scheduler` and a build pipeline are
wired into that binary and call the `record_*` methods after each round.

---

## `lilyforge/buildStatus`

A snapshot of one document's build state — never blocks, never triggers a build, always answers.

**Request** (`BuildStatusParams`):

```jsonc
{ "textDocument": { "uri": "file:///score.ly" } }
```

**Response** (`BuildStatusResult`):

```jsonc
{
  "version": 1,
  "inFlight": false,
  "last": {
    "status": "succeeded-with-warnings", // "succeeded" | "succeeded-with-warnings" | "failed" | "timed-out" | "cancelled" | "not-run"
    "cache": "miss",                      // "hit" | "miss"
    "recordedAtUnixMs": 1754305200000
  }
}
```

A document with no recorded status yet — nothing has ever called `record_build_status` for it, or
the URI doesn't resolve to a currently-open document — answers `{"version":1,"inFlight":false,
"last":null}`, not an error. `last.status` deliberately drops `lilybuild::BuildStatus::NotRun`'s
internal `reason` string: a future incompatible shape change is what `version` exists to signal,
not an internal diagnostic string smuggled onto today's wire contract.

## `lilyforge/pointAndClick`

A thin, versioned wrapper over `lilybuild::SourceMap`'s bidirectional query surface — resolve a
source position to the rendered SVG region(s) it produced, or a previously issued region handle
back to its source location. Both directions live under one method (`direction` is the tag),
because they are the two ends of the same correspondence, and a client wiring up click-to-PDF and
PDF-click-to-source wants one capability to check, not two.

**Request** (`PointAndClickParams`), source → regions:

```jsonc
{
  "direction": "sourceToRegions",
  "textDocument": { "uri": "file:///score.ly" },
  "position": { "line": 0, "character": 2 }
}
```

region → source:

```jsonc
{
  "direction": "regionToSource",
  "textDocument": { "uri": "file:///score.ly" },
  "region": 3
}
```

**Response** (`PointAndClickResult`) — the side not asked for is always empty/`null`, never
fabricated to fill the other shape:

```jsonc
{ "version": 1, "regions": [3], "location": null }
```

```jsonc
{ "version": 1, "regions": [], "location": { "uri": "file:///score.ly", "range": { "start": {"line": 0, "character": 2}, "end": {"line": 0, "character": 2} } } }
```

### Why regions are opaque `u32` handles, not real region data

`lilybuild::SvgRegion` is documented, in `lilybuild::pointclick`'s own module doc, as "opaque to
callers outside this crate, by design" — its fields are `pub(crate)` solely so
`lilybuild::cache::ArtifactStore` can persist and restore a `SourceMap`, not as a public
serialisation format. Putting it on the wire directly would be exactly the public serialisation
API that documentation rules out. Instead, `lilyls` keeps a small per-document table mapping `u32`
handles to the real `SvgRegion`s a `sourceToRegions` query has actually produced, and
`regionToSource` looks a handle back up in that same table. A handle from a stale session (the
server restarted, or a rebuild replaced the retained source map) simply resolves to
`{"location": null}` — the honest answer, not an error.

## `lilyforge/grob/query` — reserved, not implemented

```jsonc
// Request
{ "textDocument": { "uri": "file:///score.ly" }, "position": { "line": 4, "character": 10 } }

// Response, today:
{ "kind": "reserved-not-yet-available" }
```

A real grob-inspection answer needs data only `groblens` and `grobtrace` can produce, and
`docs/ARCHITECTURE.md` §3.7 fixes `lilyls`'s dependency set at `lilycore`, `lilyparse`, `lilybuild`,
`lilyproject`: answering without them would mean either fabricating grob data or adding a dependency
the architecture does not permit. The desktop IDE reaches the grob tools through `lilybridge`
instead. The method name and request shape are reserved here — mirroring
`PointAndClickParams::SourceToRegions`'s own shape, so a future real implementation has the least
new surface to add — specifically so that a client can start sending it today and get a real, typed
"not yet available" back: never an unknown-method error (which would look like a client bug, not a
roadmap item), and never silently fabricated data.

## Adding a fourth `lilyforge/*` method

Should not need any change to this document's structure: add the request/response types beside the
existing three in `crates/lilyls/src/extensions/`, wire the method name into
`apps/lilyls-server/src/dispatch.rs`'s match arm (mirroring `extract_custom`'s existing use for the
other three), extend `EXTENSIONS_VERSION`'s bump policy if the change is incompatible with an
existing method's shape, and add a section here in the same request/response-example form.
