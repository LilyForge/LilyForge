# The `lilybridge` protocol

> **Purpose**: document the wire protocol precisely enough that a third-party client — over stdio
> or WebSocket, per `docs/ARCHITECTURE.md` §10's extension-point promise — can be written against
> this document alone.
> **Audience**: anyone implementing a `lilybridge` client, or reviewing a change to `lilybridge`
> itself.
> **Source of truth**: `crates/lilybridge/src/envelope.rs`, `crates/lilybridge/src/dto/`, and the
> committed `crates/lilybridge/schemas/*.json`. This document explains and cross-references them;
> where it and the code disagree, the code is correct and this document has drifted.

See [ADR-0008](adr/0008-lilybridge-boundary.md) for why this crate exists at all.

---

## 1. The envelope

Every message on the wire is one JSON object, one of four kinds
(`crates/lilybridge/src/transport/mod.rs`'s `WireMessage`), tagged by a `"kind"` field:

| `kind` | Direction | Purpose |
|---|---|---|
| `request` | client → server | Call a method, correlated by `id`. |
| `response` | server → client | Reply to exactly one `request`, by its `id`. |
| `event` | server → client | A published notification on a topic, no reply expected. |
| `cancel` | client → server | Ask that the request named by `id` stop; no reply either way. |

A `request`:

```json
{
  "kind": "request",
  "id": 7,
  "method": "project/summary",
  "params": { "...": "..." },
  "protocol-version": { "major": 1, "minor": 0 }
}
```

- **`id`** is client-generated, an unsigned integer, unique for the lifetime of the connection. A
  `response` with an `id` the client has no record of (a stale reply after a reconnect) is data the
  client detects and drops — never an error.
- **`method`** is namespaced per domain: `project/…`, `build/…`, `diagnostic/…`, `settings/…`.
- **`protocol-version`** lets a server refuse an incompatible client before even attempting to
  deserialise `params` against the wrong schema (§4).

A `response`:

```json
{
  "kind": "response",
  "id": 7,
  "outcome": { "status": "ok", "result": { "...": "..." } }
}
```

or, on failure:

```json
{
  "kind": "response",
  "id": 7,
  "outcome": {
    "status": "error",
    "error": { "code": "method-not-found", "message": "no method named `nope`" }
  }
}
```

`outcome` is the wire form of `Result<R, BridgeError>` — see `crates/lilybridge/src/envelope.rs`'s
own documentation for why it is a tagged `{"status": …}` object rather than `serde`'s default
`Result` encoding.

An `event`:

```json
{ "kind": "event", "topic": "build/42/progress", "payload": { "...": "..." }, "sequence": 3 }
```

`sequence` is strictly increasing **per topic** (never globally), so a client can detect a gap left
by coalescing (§6) by comparing consecutive sequence numbers on the same topic.

A `cancel`:

```json
{ "kind": "cancel", "id": 7 }
```

---

## 2. The uniform error model

Every failure, from any method, is a `BridgeError`:

```json
{ "code": "invalid-request", "message": "...", "domain": null }
```

| `code` | Meaning |
|---|---|
| `invalid-request` | The request could not even be parsed against its envelope. |
| `method-not-found` | `method` names nothing this server dispatches. |
| `cancelled` | A `cancel` for this request's `id` arrived before it produced a result. |
| `internal` | An unexpected server-side failure. |
| `version-mismatch` | The client's `protocol-version` is unsupported (§4). |
| `message-too-large` | A single frame exceeded the transport's configured size limit (§7). |

`domain`, when present, carries a full `DiagnosticDto` (§3) explaining a domain-level failure — a
failed build, a manifest error — so a client renders it exactly the way it renders any other
diagnostic, never by parsing `message` as prose.

---

## 3. DTO domains

Sixteen today. `ls` is a seventeenth, of a different shape entirely — see below the table.

| Domain | Schema file | Principal type | Projects |
|---|---|---|---|
| `project` | `schemas/project.json` | `ProjectSummaryDto` | `lilyproject::model::Project` |
| `build` | `schemas/build.json` | `BuildOutcomeDto` | `lilybuild::outcome::BuildOutcome` |
| `diagnostic` | `schemas/diagnostic.json` | `DiagnosticDto` | `lilycore::diagnostic::Diagnostic` |
| `settings` | `schemas/settings.json` | `SettingsDto` | `lilycore::config::Resolution<WorkbenchConfig>` |
| `pointclick` | `schemas/pointclick-at-source.json` (+3 siblings) | `AtSourceResultDto` | `lilybuild::pointclick::SourceMap` |
| `grob` | `schemas/grob-inspect.json` (+5 siblings) | `GrobDetailDto` | `groblens::model`/`groblens::manifest` |
| `geometry` | `schemas/geometry-scene.json` (+1 sibling) | `OverlaySceneDto` | `groblens::overlay::OverlayScene` |
| `trace` | `schemas/trace-provenance.json` (+5 siblings) | `ProvenanceChainDto` | `grobtrace::provenance`/`grobtrace::override_gen` |
| `toolchain` | `schemas/toolchain-inventory.json` (+6 siblings) | `ToolchainInventoryDto` | `lilytool::{registry, registration, resolve}` |
| `target` | `schemas/target-list.json` (+4 siblings) | `TargetListDto` | `lilyproject::target` |
| `catalog` | `schemas/catalog-search.json` (+3 siblings) | `CatalogSearchResultDto` | `lilyparse::builtins::catalog` |
| `artifact` | `schemas/artifact-list.json` (+3 siblings) | `ArtifactListDto` | `lilybuild` outcomes, via this session's build history |
| `platform` | `schemas/platform-capabilities.json` (+3 siblings) | `PlatformCapabilitiesDto` | the application's own capability grants |
| `manifest` | `schemas/manifest-read-result.json` (+2 siblings) | `ManifestReadResultDto` | `lilyproject::manifest::Manifest` |
| `snippets` | `schemas/snippet-list.json` (+7 siblings) | `SnippetDefinitionDto` | `lilyproject::snippet` |
| `themes` | `schemas/theme-list-result.json` (+4 siblings) | `InstalledThemeDto` | `lilybridge::theme` |

Every DTO is documented at its own definition in `crates/lilybridge/src/dto/`; this document does
not re-describe field-by-field what rustdoc already says precisely, and would drift from.

**`project` also carries the file tree**: `FileTreeDto`/`ProjectFileDto` project the Project
Explorer's file tree the same way `ProjectSummaryDto` already projects the project's identity — new
schema roots (`schemas/project-file-tree.json` and siblings), not a breaking change to the existing
one. `project/list-files`, `project/read-file`, `project/save-file`, `project/create-file`,
`project/delete-file`, `project/rename-file` and `project/move-file` are new methods under the same
domain, backed by a live, disk-facing index `crates/lilybridge/src/handlers.rs`'s `ShellState` now
keeps current via a background file watcher — see that module's own doc for the full design.
`project/save-file` accepts `has-bom` (absent: preserve the disk BOM) and `project-root` (when
present, reject a queued save after switching projects). The editor marks only the submitted
model version saved; later edits remain dirty and protected by recovery. Rename/move refuse an
existing destination; regular-file moves also refuse a destination created concurrently.

**`project` also carries the include graph**: `project/include-graph` answers with `IncludeGraphDto`
— a schema root (`schemas/project-include-graph.json`) and a live method. See §7's own entry for the
tree it now carries alongside the flat compilation unit.

**`project` also carries the project-opening lifecycle** — `project/restore-session` alone only
reopens the one project last recorded, with no method to open a previously-unknown path or switch
away from the one currently open:

- **`project/open`** (`OpenProjectParamsDto { path }` → `OpenProjectResultDto { project, layout,
  active-file? }`) opens `path` — a project directory, or a standalone `.ly` file, whose *parent*
  directory becomes the project (`Project::open` has no single-file mode; `active-file` is how the
  frontend learns which file to open as the initial tab instead of the project's default entry
  point). Unlike `restore-session`, a failure here is a real `BridgeError`: the caller just picked
  this path. Replaces whichever project was previously live — its file watcher stops
  (`LiveProject`'s own `Drop`), the Build Manager's queue/history and the retained preview/point-
  and-click state are cleared, and the new project is recorded via `RecentProjects::record`.
- **`project/close`** releases the live project (and the same per-project state `project/open`
  clears on a switch) without opening another one.
- **`project/recent`** (→ `RecentProjectsDto`) lists every project `RecentProjects` remembers, most
  recently opened first — the `Open Recent` command's data source.
- **`project/opened`/`project/closed`** — new events, published alongside the state change, for any
  consumer that wants to react to a switch without polling.

New schema roots: `schemas/project-open.json`, `project-open-result.json`, `project-recent.json`.

**`ls` also grew one method for this same fix**: `ls/reset-workspace { root }`
(`apps/lilyforge/src-tauri/src/ls_domain/sync.rs::LsState::reinitialize_workspace`), not part of
the LSP specification `ls`'s other methods translate — a second `ls/initialize` cannot rebind an
already-initialized `LanguageServer` to a different workspace (it returns `AlreadyInitialized`),
so this swaps in a fresh instance and replays the same `initialize`/`initialized` handshake. Still
a thin translation, not new LSP behaviour: nothing here decides anything `initialize` did not
already decide, just from a different call site. `apps/lilyforge`'s own `useLspSession.ts` calls
this unconditionally now, including for the first project of a session, rather than maintaining
two lifecycle paths that would have to agree.

**`build` also carries the Build Manager's queue and history**: they are *shapes* projected from
`lilybuild::scheduler::Scheduler`'s already-tracked state and `crate::handlers::ShellState`'s own
request-bookkeeping (see `BuildHistoryEntryDto`'s own doc for exactly why a chronological history is
tracked in this crate rather than in `lilybuild`, which has no such state itself), never a second
build-tracking engine.

- `dto::build::{PriorityDto, BuildQueueStatusDto, BuildQueueEntryDto, BuildHistoryEntryDto, BuildQueueSnapshotDto, StreamDto, LogLineDto, BuildLogDto, BuildRunParamsDto, BuildRunAcceptedDto, BuildCancelParamsDto, ToolchainListDto, SetAutoBuildParamsDto}`
  — new schema roots: `schemas/build-run.json`, `build-run-accepted.json`, `build-cancel.json`,
  `build-queue.json` (the queue/history snapshot, shared by the request below and its matching
  event), `build-progress.json`, `build-log.json`, `build-toolchain-list.json`,
  `build-set-auto-build.json`. `BuildQueueStatusDto` is a deliberate two-variant type distinct from
  `BuildStatusDto` — see its own doc comment for why reusing `BuildStatusDto` for a queue entry does
  not hold up against a build that has not finished yet.
- New methods: `build/run` (accepts immediately with a queue id; the outcome arrives later, over
  events — never blocks until the build finishes), `build/cancel`, `build/queue` (a one-shot
  resync of the same shape the event below pushes), `build/toolchain-list`,
  `build/toolchain-refresh` (discards the capability cache and reprobes, mirroring `lilyforge
  toolchain refresh` exactly — distinct from `build/toolchain-list`, which only re-lists whatever
  is already cached), `build/set-auto-build`.
- New events: `build/queue-changed` (a full `BuildQueueSnapshotDto`, published on every queue or
  history change — coalescing-safe because each snapshot is a complete, self-sufficient resync
  point), `build/{id}/progress` (one `BuildPhaseEntryDto` per phase transition), `build/{id}/log`
  (a cumulative `BuildLogDto` snapshot on every new line — see `BuildLogDto`'s own doc for why a
  full snapshot, not a delta, is what makes this safe under §6's coalescing rule).

**`settings` serves the Settings dialog**: `settings/schema` returns the JSON Schema of the
workbench's settings wrapped in `SettingsSchemaDto` — the same JSON Schema `lilyforge config schema`
already serves headlessly, never a second, hand-maintained description of the same shape.
`settings/set` takes one dotted key and value (`SettingsSetParamsDto`), validates it by previewing
the merged resolution at the `Runtime` layer before writing anything (never silently coerced), and
writes it at the scope the request names (§8's product-domain summary). A key `settings/schema`
marks `user-only` is refused at the workspace scope and ignored in a project's file; a `null` still
removes it there.

**`build` also redeems artifacts** for the score preview: `build/fetch-artifact` is the request
`ArtifactHandleDto`'s own doc names for turning a handle into bytes.

- `dto::build::{FetchArtifactParamsDto, ArtifactBytesDto}` — new schema roots:
  `schemas/build-fetch-artifact.json`, `schemas/build-artifact-bytes.json`.
- New method:
  `build/fetch-artifact { handle: string } -> { content-type: string, bytes-base64: string }`. This
  is the protocol-generic path — the artifact's bytes, base64-encoded inside the ordinary JSON
  envelope, exactly the "fallback shape" §7 anticipated for a transport with no binary side-channel
  (stdio, WebSocket) — and it is what a Rust-side test exercises directly
  (`crates/lilybridge/src/handlers.rs`'s own
  `a_real_build_lets_shell_state_serve_the_artifact_ and_resolve_pointclick_both_ways`). **It is not
  what `apps/lilyforge`'s own webview uses for a real preview page.** That hot path is a custom
  `lilyforge-artifact://` URI-scheme protocol `apps/lilyforge/src-tauri/src/main.rs` registers
  directly on the `tauri::Builder` chain (Tauri v2's `register_asynchronous_uri_scheme_protocol`),
  entirely outside this envelope: the webview's own
  `fetch('lilyforge-artifact://localhost/{handle}')` is resolved by that handler, which reads
  `ShellState::read_artifact_bytes(handle)` (a thin, additive public method — see its own doc) off
  the async runtime's blocking pool and responds with the raw bytes and the right `Content-Type`
  header, no JSON, no base64, no envelope at all: the most efficient path is not to round-trip the
  SVG through the JSON envelope as a base64 string for a multi-megabyte page. Both paths resolve the
  same handle -> path lookup (`crate::preview::PreviewState::artifact_path`); neither duplicates the
  artifact store — see `docs/DEPENDENCIES.md` §3.26 and `apps/lilyforge/README.md`'s "Preview
  architecture" section for the fuller comparison, including why the custom protocol needed no new
  entry in `apps/lilyforge/src-tauri/capabilities/ default.json`: a `register_*_uri_scheme_protocol`
  handler is not part of the Tauri v2 command ACL at all, only `tauri.conf.json`'s CSP `connect-src`
  gates whether the webview may `fetch()` it, which is why that file's CSP now lists
  `lilyforge-artifact:`, WKWebView's explicit `lilyforge-artifact://localhost` origin, and (for the
  Windows/Android per-platform origin shape) `http://lilyforge-artifact.localhost` alongside the
  existing `ipc:` entries.

**The `pointclick` domain**: a thin, verified projection of
`lilybuild::pointclick::SourceMap::at`/`at_region` — see `crates/lilybridge/src/dto/pointclick.rs`'s
own module doc for the full reasoning behind its two deliberate shapes (an index-based
`SvgRegionDto`, not `{ artifact, element_id }`; a `build: string` id in every request, since this
crate retains one `SourceMap` per completed build, not a single global one —
`crate::preview::PreviewState`'s own module doc explains why that map is a fresh re- derivation from
`SourceMap::build`, never a reuse of a build's own cached one, and why that is a real, honest,
additive use of `lilybuild`'s tested public API rather than a workaround).

| Schema file | Principal type |
|---|---|
| `schemas/pointclick-at-source.json` | `AtSourceParamsDto` |
| `schemas/pointclick-at-source-result.json` | `AtSourceResultDto` |
| `schemas/pointclick-at-region.json` | `AtRegionParamsDto` |
| `schemas/pointclick-at-region-result.json` | `AtRegionResultDto` |

- `pointclick/at-source { build: string, position: SourcePositionDto } -> { regions: SvgRegionDto[] }`
  — the cursor-to-highlight direction ("source → highlight"). Every region whose source position
  matches, never truncated to a first one (the chord/broken-spanner one-to-many case). An empty
  array for a build this session no longer has indexed, or a position with no correspondence — never
  an error (this crate's "failure is data" policy).
- `pointclick/at-region { build: string, region: SvgRegionDto } -> { position?: SourcePositionDto }`
  — the click-to-source direction ("click → source"). `position` omitted (not `null`, per this
  crate's own convention) for the same "no correspondence" case, and for the same reason never an
  error.
- `SourcePositionDto { uri: string, position: PositionDto }` — deliberately **not**
  `crate::dto::diagnostic::LocationDto`: every `SourceMap` entry is a zero-width point
  (`TexteditUri::to_span`'s own `Span::empty`), never a range, so this type says a single
  `position`, not a `start`/`end` pair, rather than asking a caller to remember an implicit
  `start == end` convention.
- `SvgRegionDto { artifact-index: number, element-index: number }` — mirrors
  `lilybuild::pointclick::SvgRegion` exactly: which SVG artifact (a position in the build's own
  *unfiltered* `BuildOutcomeDto.artifacts`, matching the array the frontend already has from the
  Build Manager's history), and which `textedit:` anchor within it, in document order. The frontend
  computes the same `element-index` by counting an inlined SVG's own `<a>` elements
  (`apps/lilyforge/src/preview/pointclick/svgAnchors.ts`) — never by reading what any one of their
  `href`s actually says.

### `grob`, `geometry` and `trace`

The envelope, dispatch loop and schema pipeline were first built against a test-only, fictitious
domain, specifically to prove that adding a real one later would be additive — a new `dto` module
and a dependency line, never a redesign. The grob tools collected on that bet:
`groblens.workspace = true` and `grobtrace.workspace = true` were added to
`crates/lilybridge/Cargo.toml` (both already `services`-rank in `layers.toml`, `lilybridge` is
`boundary`, so the edge needed no `layers.toml` change at all), three new `dto` modules were added,
and `crate::handlers::register_grob_handlers` registers their methods — `envelope`, `dispatch` and
`bus` needed **zero** changes, exactly as predicted. The fictitious domain itself
(`dto::fictitious`, the `fictitious-fifth-domain` feature, `tests/fictitious_fifth_domain.rs`) was
then deleted, per its own stated instruction.

**Session state**: `crate::grob::GrobState` holds one `GrobBuildIndex` per completed build that
produced a `Manifest` artifact (`BuildRunParamsDto.instrumented`), built eagerly in the same
background task `crate::preview::PreviewState::index_build` already runs in
(`crate::handlers::run_tracked_build`) — the manifest-derived `GrobTree`, its per-page spatial/
overlay indices, and the build's own SVG artifact paths. It deliberately holds **no** `Vfs` of its
own, unlike `PreviewState`: a provenance or override-proposal query needs its
`groblens::sourcemap::GrobSourceMap` and its `lilyparse::semantic::ContextTree`/`FileId` to agree
on the same `Vfs`-minted `FileId` space, and the context tree can only be built fresh, per request,
against the source text as it currently stands — so `trace/provenance`/`trace/propose`/
`trace/verify` each assemble a throwaway static analysis per call
(`crate::handlers::build_static_analysis`), mirroring
`apps/lilyforge-cli/src/cmd/grob.rs::build_static_analysis` exactly, translated from "once per CLI
invocation" to "once per bridge request." See `crate::grob`'s own module doc for the full reasoning.

**`build` grew one field for this domain**: `BuildRunParamsDto.instrumented: boolean` (default
`false`) — the same thing `lilyforge build --instrumented` requests on the command line. An
instrumented build attaches `groblens`'s probe and runs directly through
`lilybuild::process::Builder`, **never** through `state.scheduler`: it is a diagnostic operation,
not the repeated, cacheable workload the scheduler and artifact cache exist to make cheap, the same
reasoning `apps/lilyforge-cli`'s own `build_instrumented` already established. A **known, disclosed
limitation** inherited from this: `build/cancel`'s target-based cancellation cannot reach an
in-flight instrumented build, matching the CLI's own `--instrumented` path, which has never been
cancellable either.

Methods:

- `grob/hit-test { build, page, point: [x, y], radius } -> { grobs: GrobIdDto[], boxes?: RectDto[] }`
  — wraps `groblens::query::SpatialIndex::hits` directly; the backend does the hit-testing and the
  ranking (nearest first, then smallest box first), the frontend supplies coordinates and radius
  (ADR-0004). `boxes` is index-aligned with `grobs`: each hit's absolute bounding box, which the
  preview's hover card outlines.
- `grob/inspect { build, id: GrobIdDto } -> { detail?: GrobDetailDto }` — the full detail view:
  type, interfaces, `cause-engraver` (which despite its name carries the causing music *event*'s
  name, or a causing *grob*'s type name — `docs/GROBLENS-PROBE.md` §5; the field name is kept for
  protocol stability), system/page, **both** `x-parent` and `y-parent` as separate
  optional fields (never collapsed — `docs/GLOSSARY.md`'s `reference point` entry calls that "lying"),
  extents, broken-spanner pieces, and the property snapshot when the manifest carries one.
- `grob/query { build, kind?, interface?, page?, measure?, moment? } -> { grobs: GrobSummaryDto[] }`
  — a thin pass-through to `groblens::query::QueryFilter` plus the separate page/measure/moment
  query axes `groblens::query::temporal` exposes (`QueryFilter` itself carries no `page` field, so
  these stay distinct params, not folded into one filter object).
- `grob/source { build, id: GrobIdDto } -> { position?: SourcePositionDto }` — jump-to-source,
  resolved directly from `groblens::sourcemap::GrobSourceMap::span_of` (a cheap, `Vfs`-only lookup —
  no `ContextTree`/`BuiltinDb` needed, unlike `trace/provenance`/`trace/propose`). Reuses
  `pointclick`'s own `SourcePositionDto` shape rather than inventing a second one.
- `geometry/scene { build, page, viewport? } -> OverlaySceneDto` — every `OverlayPrimitiveDto` for
  the page, already culled to `viewport` server-side (`groblens::overlay::OverlayScene::culled`)
  when one is given, never a client-side filter of an already-fetched full scene. Coordinates cross
  the wire exactly as `groblens::overlay::OverlayPrimitive` already resolved them.
- `trace/provenance { build, source, grob, property-path, with-trace?, entry?, profile? } ->
  { chain?: ProvenanceChainDto }` — a `grobtrace::provenance::provenance` call. `with-trace`
  defaults to `false`: `trace_events` stays empty (`TraceCompleteness::Unavailable`), exactly what
  `lilyforge grob why` already does with no `--trace`. `with-trace: true` is the on-demand "Get
  trace evidence" action (§8 has the full account): a fresh instrumented rebuild, narrowly filtered
  to this exact grob/property, feeds a real trace stream in — an explicit, user-initiated rebuild,
  never automatic. `ContributionDispositionDto` preserves all nine `ContributionDisposition`
  variants; `winner` crosses the wire exactly as `None` when unresolved, never defaulted to an
  index.
Override proposals carry `base-revision`, the portable revision of the text used for their
ranges. The desktop refuses application if the live model differs, including unsaved changes;
users must save and regenerate the proposal. `source-revision` retains its verification role.

- `trace/propose { build, source, request: OverrideRequestDto } -> { proposal?: OverrideProposalDto
  }` — `grobtrace::override_gen::propose`, with `adjacent_same_type` (the protected-set input)
  composed from `groblens::model::GrobTree` the same way `grob/query` already composes candidate
  lists (ADR-0004: supplying `GrobId`s is data, not a decision — `propose` itself decides which of
  them actually need protecting). `OverrideRequestDto.source_revision` is `Option<u64>`: `None` for
  a first, exploratory call (trusted against whatever the source currently is), `Some(revision)` —
  the value `OverrideProposalDto.source_revision` echoed back — for a later call confirming the same
  edit, the optimistic-concurrency pattern that gives `grobtrace`'s own `StaleRevision` check
  something real to compare against. `OverrideProposalDto.diff` is a plain string for **display
  only**; `applyProposal` reads `edits` exclusively.
- `trace/verify { build, source, request, entry?, profile? } -> { proposal?: OverrideProposalDto }`
  — re-proposes, then `grobtrace::override_gen::verify`'s real overlay recompile against a freshly
  resolved `BuildRequest` (`entry`/`profile` mirror `build/run`'s own params). A **known, disclosed
  limitation inherited directly from `grobtrace::override_gen::verify` itself** (its own module doc):
  it patches only the request's *entry* file, never the proposal's own target file when the two
  differ — a proposal whose target grob's creating source is an `\include`d file other than `entry`
  is verified against the entry file's copy, the same gap `apps/lilyforge-cli`'s own `--verify` flag
  has never closed either. `VerificationStateDto` preserves all five `VerificationState` cases.
  On an untrusted project nothing is compiled and the proposal comes back `unavailable`.

Every recursive value shape (`groblens::manifest::PropertyValue::Pair`,
`grobtrace::provenance::chain::ObservedValue::Pair`) crosses the wire as **formatted display
strings** (`{value:?}`), not a recursive DTO — a self-referential JSON Schema breaks `cargo xtask
gen-ts`'s TypeScript generator (`json-schema-to-typescript`'s stack overflow on a `$ref`-cyclic
definition, confirmed directly). `grobtrace::override_gen::DesiredValue::Pair` is the one exception
that needs real round-trip fidelity (an input, not display-only data): `DesiredValueDto::List`
carries it as a flat, non-recursive array of scalars instead, which
`crate::dto::trace::resolve_desired_value` folds right-associatively into `DesiredValue::Pair`'s
real nested shape.

Every coordinate pair/triple on this wire (`dto::grob::PointDto`/`ExtentDto`,
`dto::geometry::BuildingDto`) is likewise a named struct, never a bare Rust tuple — the same
generator, for the same reason, cannot resolve a tuple's JSON-Schema `prefixItems` shape and
silently degrades every element to `unknown` (confirmed directly: `GrobDetailDto.extent-x` was
`[unknown, unknown]` in the generated TypeScript before this fix). No earlier `lilybridge` domain
had ever put a raw tuple on the wire, so this was the first domain to hit the limitation.

### The rest of the `trace` domain: the typographic debugger

Beyond provenance and the Override Generator, `trace` carries collision, spacing/break, Scheme
evaluation, callback breakpoints, the explanation engine, and geometric diff: eight `dto::trace`
roots
(`CollisionDto`/`SpacingAnalysisDto`/`BreakAnalysisDto`/`SchemeValueDto`/`BreakpointSnapshotDto`/
`ExplanationDto`/`GeometryDiffDto`/`PlatformCapabilityDto` and their request shapes), eight methods
on `crate::handlers::register_grob_handlers`, and an `AnalysisCompletenessDto` — a **different type
from `CompletenessDto`**, mirroring `grobtrace::analysis::AnalysisCompleteness` rather than
`grobtrace::trace::TraceCompleteness` (see `grobtrace::analysis`'s own module doc: one states
whether an *analysis result* is trustworthy, the other whether a *trace stream* was fully collected
— related, never conflated). `envelope`, `dispatch` and `bus` needed zero changes again, as
predicted for exactly this kind of additive growth.

**`GrobBuildIndex` grew one field for this domain**: `header: groblens::manifest::ManifestHeader`,
kept in full (previously only its `lilypond_version` string survived indexing) — every new analysis
below needs a real `grobtrace::analysis::AnalysisInput`, which borrows the whole header for staff
size and consistency checking, not merely the version string `grob`/`geometry`'s own handlers
already had enough of.

**A new module-level function, not a cached value**: `crate::dto::trace::platform_capability()`
returns `docs/SCHEME-DEBUGGER.md` §6's isolation matrix fresh on every `trace/platform-capability`
call — the Scheme console's isolation statement must never become frontend-hand-copied prose that
could drift from what the backend actually measures; centralising the table's content in this one
function (rather than duplicating it as TypeScript) is how that rule is enforced structurally, not
just by convention.

Methods:

- `trace/collisions { build, page?, proximity-threshold?, severity-thresholds?, axis? } -> { collisions: CollisionDto[] }`
  — `grobtrace::collision::collisions`, with every `CollisionOptions` field overridable, mirroring
  `lilyforge grob collisions`'s own flags exactly. `CollisionDto.responsible` is omitted on the wire
  (not `null`) when no property-provenance evidence distinguishes a side — the same "report both
  participants without assigning blame" default `grobtrace` establishes.
- `trace/spacing { build, system? } -> { analysis?: SpacingAnalysisDto }` —
  `grobtrace::spacing::horizontal::horizontal_spacing`. `ideal-distance`/`minimum-distance` are
  always `null`: no probe generation observes spring/rod data yet, carried honestly through
  `AnalysisCompletenessDto::Partial` rather than omitted.
- `trace/break-analysis { build, scope } -> { analysis?: BreakAnalysisDto }` —
  `grobtrace::spacing::breaking::break_analysis`. `scope: "page"` never reports a `selected` break
  (`groblens::manifest::GrobRecord::page` is always `0` in this probe generation) — the exact same
  honest gap `grob/query`'s own `page` filter needed `SvgIndex` correlation to close, here left open
  rather than guessed: the analysis never claims why one feasible global solution beat another.
- `trace/diff { before-build, after-build, policy? } -> { diff?: GeometryDiffDto }` —
  `grobtrace::diff::diff` between two already-indexed builds; the before/after comparison mode. A
  staff-size mismatch (`grobtrace::diff::DiffError::StaffSizeMismatch`) is a real
  `BridgeError.invalid-request`, not an absence — the one place this domain's handlers return a
  typed refusal instead of degrading to `{}`, matching this crate's own EH-4 convention for a
  genuine refusal versus a build simply not being indexed.
- `trace/explain { build, page?, proximity-threshold?, compare-with? } -> { explanation?:
  ExplanationDto }` — composes `grobtrace::collision::collisions` (and, when `compare-with` names a
  second indexed build, `grobtrace::diff::diff`) into `grobtrace::explain::explain`, the same
  composition `lilyforge grob explain` performs. `ExplanationInput.provenance` is always empty here
  — per-claim provenance-based responsibility needs a resolved `ProvenanceChain` per (grob,
  property) pair, a per-claim follow-up query this handler does not attempt; a **known, disclosed
  scope reduction**, not a silent omission (§8 below).
- `trace/eval { expression, entry?, profile?, timeout-secs?, trust } -> SchemeEvalResultDto` —
  `grobtrace::scheme::process::eval`, run in a fresh, dedicated `lilybuild::process::Builder`
  process, never the caller's own build. Trust-gated **exactly** the way `build/run` gates an
  ordinary build (`lilyproject::trust::TrustStore`, refused with `trust: false` on an untrusted
  project) — the identical confirmation flow, not a second one invented for the Scheme console.
  `SchemeValueDto` mirrors every `SchemeValue` variant; `List`/ `ImproperList` elements are
  `SchemeLeafDto`, one level of real typing deep, not a second recursive `SchemeValueDto` layer —
  see `crate::dto::trace::SchemeLeafDto`'s own doc for the `json-schema-to-typescript`
  stack-overflow this design avoids (confirmed directly against this exact type, the same class of
  bug §3's `Pair`-flattening note already records).
- `trace/breakpoints { entry?, profile?, spec: BreakpointSpecDto } -> BreakpointsResultDto` —
  `grobtrace::scheme::breakpoint::evaluate` over a fresh, narrowly-filtered **dedicated debug
  rebuild** (`crate::handlers::collect_trace_for_breakpoints`, the identical
  `grobtrace::trace::collect::prepare` machinery `trace/provenance`'s own `with-trace` path
  already established) — never a live pause inside the user's ordinary build. Every
  `BreakpointSnapshotDto.completeness` is always `Unsupported { capability: "callback-entry" }`,
  by construction (`grobtrace::scheme::breakpoint`'s own module doc); the result's own top-level
  `completeness` is the *rebuild's* trace-collection completeness instead (`CompletenessDto`, not
  `AnalysisCompletenessDto` — the two are never conflated, see this section's own opening note).
- `trace/platform-capability {} -> PlatformCapabilityDto` — no build or project required.
  `docs/SCHEME-DEBUGGER.md` §6's table, verbatim, sourced from `crate::dto::trace::platform_capability`
  and stamped with this process's own `std::env::consts::OS`.

### The `project` domain: the new-project wizard

Two additive methods, driving `lilyproject::template`'s real, already-committed
`templates()`/`instantiate()` directly — no new domain crate dependency, `lilyproject` was already a
legitimate `lilybridge` dependency (`crate::dto::project`'s own module doc). Neither method requires
a project to be open: the catalogue is static, and instantiation targets a brand-new directory the
frontend's own native folder picker names.

- `project/templates {} -> { templates: TemplateDto[] }` — `lilyproject::template::templates()`,
  verbatim.
- `project/create-from-template { id, into, vars: TemplateVarsDto } -> { files: string[] }` —
  `lilyproject::template::instantiate`. `TemplateVarsDto` mirrors `TemplateVars` exactly — `title`/
  `composer`/`instrument`, no more, no fewer, so the wizard's own form cannot silently support a
  variable `lilyproject` does not. `TemplateNotFound`/ `TargetNotEmpty` (an existing, non-empty
  target directory) surface as a real `BridgeError.invalid-request` carrying
  `lilyproject::error::ProjectError`'s own message, never silently merged into a user's existing
  files.

CLI equivalence, checked directly against `apps/lilyforge-cli/src/cmd/project.rs`: `project/templates`
matches `lilyforge project templates` exactly; `project/create-from-template` matches
`lilyforge project new <PATH> --template <ID> [--title][--composer][--instrument]` exactly, field
for field. No gap.

### The `project` domain: generated projects

Four methods over `lilyproject::instrumentation`, registered by
`domain::generate::register_generate_handlers`. None needs an open project. The specification and
the generated project travel as `lilyproject`'s own types (its `schema` feature derives `JsonSchema`
on them) rather than a field-by-field mirror, because they already are a versioned, kebab-case,
`deny_unknown_fields` wire format — the one `instrumentation.toml` and
`lilyforge project generate --json` use ([PROJECT-GENERATION.md](PROJECT-GENERATION.md)).

- `project/instrumentation-catalog {} -> InstrumentationCatalogDto` — the instrument catalogue and
  presets, every clef, tuning, paper size and MIDI name a specification may use, the note-name
  languages of each embedded release, the oldest supported LilyPond and `spec-version`.
- `project/generate-preview { spec, into?, save-spec? } -> { problems, project?, destination? }` —
  pure: generates in memory and reports why `into` cannot receive a project right now
  (`destination.code` is `project.create.not-empty`, `.parent-missing`, …). Writes nothing.
- `project/generate { spec, into, save-spec? } -> { created, root, files, problems, refusal? }` —
  all files or none (PROJECT-GENERATION.md §6). A specification with errors or an occupied
  destination is an answer with `created: false`, not a `BridgeError`.
- `project/generate-validate { spec, into? } -> { problems, toolchain?, builds }` — stages the
  project under the cache directory, opens it, and builds the default score and the first part with
  the `check` profile through the shell's own scheduler. Cancelling the request cancels the running
  LilyPond and removes the staging folder. No queue entry, history row or preview slot is created
  for a project nobody has opened. A specification with errors builds nothing.

CLI equivalence: `project/generate` is `lilyforge project generate PATH --spec FILE [--save-spec]`,
`project/generate-preview` its `--dry-run --print --json`, `project/instrumentation-catalog`
`lilyforge project instruments`; validation is `lilyforge build PATH` and `--entry parts/…` once
the project exists.

### `settings/fonts`

`settings/fonts { refresh? } -> { families: [{ name, monospaced, ligatures }] }`: the font families
installed on this computer, for `editor.font-family`, sorted by name. The first request scans the
platform's font folders on the blocking pool (`lilycore::fonts`) and the session keeps the answer;
`refresh: true` scans again. An empty list is an answer, not an error. `editor` gained
`font-family` (one family name, validated: no quotes, commas, semicolons or braces) and
`font-ligatures`, both `immediate`.

`editor.inlay-hints` — `on` (default), `off` or `while-pressed` (drawn only while Ctrl+Alt, Ctrl+Option
on a Mac, is held) — is `immediate`; the editor maps it to Monaco's `inlayHints.enabled`.

### `preview/fonts`

`preview/fonts { families: [name] } -> { faces: [{ family, weight, italic, bytes-base64 }] }`: the
font files for those `font-family` values of a score's SVG pages that the webview cannot find by
name. The pages name their text fonts without carrying them. `LilyPond Serif`, `LilyPond Sans Serif`
and `LilyPond Monospace` resolve as `LilyPond`'s own font configuration does (C059, Nimbus Sans,
Nimbus Mono PS, then its fallbacks), from the default installation's `fonts/otf` and then the
platform's font folders. Any other name is looked for in `fonts/otf` only: the webview draws an
installed font by its name (`lilycore::fonts::score_faces`). At most four faces per family — regular, bold and their italics.
A family nothing is found for has none. Font collections, variation fonts and files over 16 MB are
not sent.

So that those are the names the pages carry, `build/run` of an SVG profile with `LilyPond` 2.26 or
later adds a second `-dinclude-settings`, `lilyforge-print-fonts.ly` in the output directory, which
makes the PDF output's default text fonts the SVG output's too. Without it `LilyPond` engraves SVG
with the system's `serif`, `sans` and `monospace`, and lines and pages can break elsewhere than in
the PDF. A score's own font settings still win. `lilyforge build` does not add it.

### The `themes` domain — installable themes

`themes/list`, `themes/install { source }` and `themes/uninstall { id }` project the installed
themes in the configuration directory's `themes/` (`lilybridge::theme`). Each installed variant
comes with the CSS custom properties it sets, already validated as hex colours, so the frontend
applies them without a theme model of its own. `schemas/theme-file.json` is not a wire shape: it is
the portable theme file itself, generated here so the schema-drift check covers the contract a
theme builder writes to. `appearance.theme` also takes an installed theme as `family/variant`. See
[`THEMES.md`](THEMES.md).

### The `playback` domain

Eight methods over `lilyplay`, registered by `domain::playback::register_playback_handlers`. One
session at a time; opening another, closing the project and shutting the application down each close
the one there is. Positions on this boundary are the editor's (0-based line, UTF-16 character); the
bridge converts to and from the performance trace's own (1-based line, code point) by reading the
file the build compiled ([MIDI-PLAYBACK.md](MIDI-PLAYBACK.md)).

- `playback/outputs {} -> { audio, ports }` — each `listed { devices }`, `not-built`,
  `failed { reason }` or `timed-out` (enumeration runs off the dispatch thread, bounded at 5 s).
- `playback/open { build-id, score?, output? } -> opened { session } | refused { refusal }` — plays
  `score` (the N-th MIDI file of the build, as `lilybuild` confirmed them) through `output`, or
  through the `playback.*` settings when `output` is absent. The session carries its tracks, the
  mapping's overall state and coverage, the output and voice actually used, and its first state.
  Refusal codes: `playback.no-build`, `.no-artifact`, `.unsupported-file`, `.no-output`,
  `.device-not-found`, `.output-failed`.
- `playback/control { session-id, action, … } -> PlaybackStateDto` — `play`, `pause`, `stop`,
  `seek { micros }`, `speed { percent }`, `volume { db }` (−30 to +12, clamped; the synthesizer
  only), `mute { track, muted }`, `solo { track, soloed }`. `PlaybackStateDto` carries `volume-db`.
- `playback/state { session-id } -> PlaybackStateDto` — also published on **`playback/state`**
  whenever it changes, at most every 50 ms: transport, position in time and bars, tempo, speed,
  mute and solo, `fault`, `late-blocks`, `stale` and `following { state, origins, unmapped }`.
- `playback/locate { session-id, position } -> { state, origin?, times }` — when the note written at
  (or nearest before) a position sounds.
- `playback/source-edited { path } -> {}` — the editor changed a file; the session becomes
  `stale { source-edited }` and pauses if its trace names that file.
- `playback/resume { session-id, build-id, anchor? } -> resumed { session, remap } | refused` — opens
  the newer build with the same output, speed, mute and solo (tracks matched by name), positioned by
  `remap`: `anchor`, `anchor-nearest`, `nearest-verified` or `start`. The stale session is closed.
- `playback/close { session-id } -> {}` — also announced on **`playback/closed`**.
- **Following the settings.** A session opened without `output` takes `playback.*` from the settings
  and keeps following them: a `settings/set` of `playback.volume` applies to it at once, and one of
  `playback.backend`, `.device` or `.soundfont` reopens it on the new output **under the same id**, at
  the same position and transport state with the same speed, volume, mutes and solos, published on
  **`playback/session`** (a `PlaybackSessionDto`). If the new output does not open, the session keeps
  the old one and **`playback/output-refused`** carries `{ session-id, refusal }`. A session opened
  with an explicit `output` does not follow.

Two additions outside the domain carry it: `build/run` takes `performance-trace`, and every build
of a target a session is proofreading loads the performer whether or not it was asked; and the
`build` domain's artifact kinds gain `performance`, while `midi` artifacts are now confirmed.

CLI equivalence: `playback/outputs` is `lilyforge playback devices --json`; `playback/open` and
`control` are `lilyforge playback play FILE [--backend] [--device] [--soundfont] [--from]
[--until] [--speed] [--mute] [--solo]`; the artifact itself is `lilyforge midi inspect FILE`.
`locate`, `source-edited` and `resume` follow an interactive session through an editor and have no
headless analogue.

### The `project` domain: the Metadata Explorer

One additive, read-only method projecting `lilyparse`'s own AST and
[`lilyparse::semantic::ContextTree`] — never a build, never `groblens`/`grobtrace`. No project needs
to be open; `source` names one file directly, matching this domain's other single-file methods
(`trace/eval`, `pointclick/at-source`).

- `project/metadata { source: file-uri } -> { metadata?: ProjectMetadataDto }` —
  `crate::dto::metadata::ProjectMetadataDto`. Every `\header`/`\paper`/`\layout` block's fields at
  every level (file, `\book`, `\bookpart`, `\score`), projected as raw, unparsed source text — never
  a merged "effective" value across levels, see `crates/lilybridge/src/dto/metadata.rs`'s own module
  doc for why that resolution is deliberately not computed (the explorer renders analysis, and does
  not extend it). `context_tree` is `None`, not an empty tree, when the file's own `\version` names
  no line this crate has a committed `BuiltinDb` for — never a guessed or defaulted version.
  `metadata` itself is `None` when `source` cannot be read or does not parse at all.

CLI equivalence, checked directly against `apps/lilyforge-cli/src/cmd/project.rs`'s `metadata()`:
`project/metadata` matches `lilyforge project metadata <FILE>` field for field. The CLI
independently re-implements the same parse → `AstNode::cast` → `ContextTree::build` walk rather
than sharing code with `lilybridge` (this codebase's established CLI/bridge duplication
convention, `build_static_analysis` in `apps/lilyforge-cli/src/cmd/grob.rs` and
`crates/lilybridge/src/handlers.rs::build_project_metadata` being the precedent). No gap.

### The `project` domain: guarded multi-file replace

Search results carry a portable revision of the complete text searched, including an open
buffer's overlay. Each `FileEditDto` must echo it as `base-revision`. A missing or stale revision
refuses the entire operation; the desktop asks users to save modified targets and search again.

- `project/replace-in-files { edits: FileEditDto[] } -> { files-changed: string[] }` resolves
  UTF-16 ranges, refuses overlapping edits, and commits through `lilycore::fileset`. Every file is
  verified and staged before writing, then verified again. A commit failure rolls back earlier
  writes; incomplete rollback explicitly names unrestored paths in the error. The UI displays
  failures. A failed operation does not erase the previous successful undo record.
- `project/undo-replace {} -> { files-restored: string[] }` restores the one most recent
  successful replacement, preserving exact bytes including BOMs. It verifies that every target
  still contains the replacement's output before restoring any file. A newer save refuses undo;
  an I/O failure retains the record for retry. An empty result means nothing was pending.

Both operations finish bookkeeping even when the transport caller cancels. The file set has
per-file crash atomicity, not a persistent multi-file journal: a process stop between renames
can leave a mixed set, and external writes after the final verification are not protected by a
filesystem compare-and-swap. These limits are documented in `lilycore::fileset`.

### The `ls` domain: a generic LSP pass-through, not a bespoke DTO set

`apps/lilyforge/src-tauri`'s `ls_domain` module registers one `Dispatcher` handler per LSP method
Monaco needs — `ls/textDocument/hover`, `ls/textDocument/completion`, and so on, one per method the
editor uses. Every such request/response type is `lsp_types`' own (the same crate `lilyls` itself
uses); no LilyForge-specific request/response DTO exists for this domain, and none is generated into
`schemas/` or `@lilyforge/lilybridge-client` — a client speaking this domain needs
`vscode-languageserver-protocol`'s own TypeScript types (or an equivalent LSP type package), not
this crate's generated bindings. Every handler is a pure translation — deserialise params, call the
matching `lilyls::LanguageServer` method, serialise the result — enforced mechanically by
`cargo xtask check-ls-handlers`, not only by review.

Two methods this domain registers have no matching LSP-specification request at all —
`ls/reset-workspace` (above) and `ls/workspace-search` (below) — both this application's own bridge
between something `lilyls` needs and something the LSP specification never anticipated. Both are
still thin translations, still checked by `cargo xtask check-ls-handlers`; their params/result types
are `lilyls::search`'s own (`WorkspaceSearchParams`/`WorkspaceSearchMatch`/`WorkspaceSearchResult`),
not `lsp_types`', for the same reason `ResetWorkspaceParams` is this module's own type — neither
concept exists in the LSP specification for `lsp_types` to have a type for.

- `ls/workspace-search { query, is-regex?, case-sensitive? } -> { matches, truncated, error? }` —
  `LanguageServer::workspace_search`: `query` against every file every open project's own file
  index lists (`ProjectIndex::files`, matched one line at a time — a match therefore never spans a
  line break, the same limitation every mainstream editor's find-in-files has by default), whether
  or not any editor tab has that file open. `matches` is capped at 1000 (`truncated: true` past
  that point, search stopped early rather than building an unrenderable list); `error` carries the
  regex compiler's own message when `is-regex: true` and `query` does not compile, so a malformed
  pattern is reported honestly rather than indistinguishable from "no matches."

Two things this domain deliberately does not do:

- **No new cancellation mechanism.** `ls/*` requests use the same `CancelRequest`/
  `Dispatcher::cancel` path every other domain does. Six methods (`prepare_rename`,
  `folding_range`, `selection_range`, `document_link`, `inlay_hint`, `signature_help`) accept no
  `CancellationToken` in `lilyls`'s own signature and build one internally — cancellation still
  interrupts them at the dispatcher layer, just not inside `LanguageServer`'s own computation.
- **No position-encoding negotiation logic on the frontend.** Monaco's own model always indexes in
  UTF-16 code units, matching LSP's mandatory default, so `docs/POSITION-ENCODING.md` §3's
  negotiation always lands there for this client — stated here explicitly rather than left for a
  reader to wonder whether UTF-8 support was forgotten.

**Conventions every DTO follows** (matching `apps/lilyforge-cli/src/json.rs`'s own, which this
crate's DTOs canonicalise): `kebab-case` field names; an absent optional value is **omitted**, never
`null`; a file location is a `file://` **URI** plus a UTF-16 `line`/`character` range (LSP's own
convention, since Monaco is the reference consumer), never a bare path string and never an internal
`FileId`.

**Binary payloads never cross this envelope inline.** An `ArtifactHandleDto` carries an opaque `id`,
its `kind`, its `format` and its `size` — never a path, never bytes. Redeeming an `id` for content
is `build/fetch-artifact` (§3 above), answered outside the coalesced event stream so a large SVG
never blocks it — and, in `apps/lilyforge` itself, usually not through this envelope at all, via the
`lilyforge-artifact://` custom protocol §3 also describes.

---

## 4. Version negotiation

The first exchange of a session is a handshake: the client states the inclusive range of
`ProtocolVersion`s it supports, and the server replies with the version the session will use, or a
`version-mismatch` `BridgeError` naming what it supports. See `crates/lilybridge/src/version.rs`'s
`negotiate` for the exact algorithm.

**Compatibility rule**: two versions are compatible when their `major` matches. Every subsequent
`request` in the session carries the negotiated `protocol-version`, and a server refuses (rather
than attempts to interpret) a request whose major does not match what was negotiated.

**Backward-compatibility rules within one major version**, enforced by
`crates/lilybridge/src/version.rs`'s `diff` against the archived `schemas/v1/` snapshot:

1. A field may be **added** if it is optional.
2. A field may **not** be removed, and may not be **narrowed** (its type no longer a superset of
   what it accepted before).
3. A field that was optional may **not** become required.
4. An enum variant may be **added**, but may **not** be **removed**.

The comparison follows references, lists, maps and unions, so a change deep inside a payload counts.
It does not report a field that stops being required, because a schema does not say which side
writes it: that one is for the review. The archive holds every schema of protocol `1.0`.

---

## 5. Transports

The same envelope crosses all three; a transport's only job is framing.

- **stdio**: `Content-Length: N\r\n\r\n<json>`, matching `apps/lilyls-server`'s own LSP framing
  convention, so a user running both binaries sees one style. See
  `crates/lilybridge/src/transport/stdio.rs`.
- **WebSocket**: one `WireMessage` per WebSocket text frame — no additional length-prefixing, since
  WebSocket framing already delimits messages. See `crates/lilybridge/src/transport/websocket.rs`.
- **Tauri IPC** (behind the `tauri-ipc` Cargo feature, off by default): Tauri's own command/event
  mechanism, translated into the same `dispatch::Dispatcher` call the other two transports make.
  See `crates/lilybridge/src/transport/tauri.rs` and `docs/DEPENDENCIES.md` §3.22 for why this
  dependency is optional and what it costs.

Every transport enforces a **per-frame size limit** (16 MiB by default), refusing an oversized
frame with `message-too-large` rather than truncating or buffering without bound.

---

## 6. The event bus

Filtered subscriptions (`crates/lilybridge/src/bus.rs`'s `TopicFilter`: an exact topic, a
`prefix/*` wildcard, or every topic), a bounded per-subscriber queue, and a stated coalescing rule:
an event immediately following another on the **same topic** replaces it in the queue rather than
being appended, so a subscriber never has to drain a burst of identical-shape updates it does not
care about intermediate values for. When the bound is still exceeded — a burst spanning several
topics — the oldest entries are evicted and replaced with an `Elided { count }` marker, delivered
in the position the eviction happened, mirroring `lilybuild::outcome::RawLog`'s own head/tail
elision design. Ordering is guaranteed **per topic**: events on one topic are always delivered in
emission order, even under coalescing.

A heartbeat publishes on the reserved topic `$/heartbeat` at a configured interval, so a client can
tell "quiet because nothing is happening" from "the connection died."

---

## 7. Cancellation and streaming

A `cancel` for a request's `id` cancels it via the same `lilycore::cancel::CancellationToken` every
domain crate already accepts (AC-3) — no parallel cancellation mechanism. A `cancel` for an unknown
or already-finished `id` is a no-op, never an error.

A long-running request (a build) may publish `event`s on the request-scoped topic
`request/{id}/progress` before its final `response` — see
`crates/lilybridge/src/envelope.rs`'s `progress_topic`.

---

## 8. What is not implemented yet

What remains genuinely unimplemented:

- ~~**Trace collection is not yet requested from any build this session drives.**~~ **Closed**, as
  an explicit, user-initiated action rather than an automatic one:
  `trace/provenance { with-trace: true, entry?, profile? }` runs a fresh, narrowly-filtered
  instrumented rebuild (`crate::handlers::collect_trace_for_property`, on top of
  `grobtrace::trace::collect::prepare`) scoped to exactly the requested grob's type/context path
  and the requested property's own top-level name, reads the resulting trace stream, and feeds it
  into `grobtrace::provenance::provenance` for real. `with-trace: false` (the default, and the
  only behaviour before this fix) is unchanged: the cheap, manifest-only path, whose chain still
  reports `CompletenessDto::Unavailable` for every trace-dependent contribution. The narrow scoping
  is deliberate, not a shortcut: `grobtrace::trace::TraceFilter`'s own field documentation states
  its design is "narrow trace for one user query," and a broad, unfiltered collection on every
  instrumented build risked `TraceLimits::DEFAULT`'s own safety bounds on a real score for no
  benefit most queries never need. A rebuild is seconds, not the plain fetch's own <150ms budget,
  which is why this stays opt-in rather than becoming the new default.
- ~~**`trace/verify` cannot report `VerificationStateDto::Passed`.**~~ **Closed** inside
  `grobtrace::override_gen::verify` itself (not at the `lilybridge`/CLI caller level — every caller
  gets this for free with no code change of their own), in the same follow-up pass as the two
  fixes above. Real re-derivation needs a trace, never a manifest re-read
  (`groblens::manifest::GrobRecord::properties` is always empty in this probe generation,
  `docs/GROBLENS-PROBE.md` §4.3 — the exact same finding that motivated the `with-trace` fix
  above): `verify` now runs **two** additional real, instrumented, trace-collecting rebuilds after
  the plain compile-succeeds check — the edited overlay (to read the target's real post-edit
  value from its `TraceEventKind::PropertyObserved` stream) and the original, unedited source (as
  the baseline every `protected_non_targets` grob's pre-edit value is diffed against) — both
  filtered narrowly to the target's own grob type and property, the same `TraceFilter` design
  `with-trace` already established. `Passed` is reported only when the target's value matches
  `OverrideRequest::desired_value` **and** every protected grob with paired before/after evidence
  is unchanged; a `TraceCompleteness` short of `Complete` on either rebuild, or no observation of
  the target at all, degrades to `Inconclusive` — never a guess. This is a real behavioural change
  for every existing caller: `verify` now costs three real LilyPond builds instead of one, which
  is why it stayed an occasional, explicit user action rather than anything gated on a latency
  budget. **Not exercised end to end against a real `propose()` output in this environment**: the
  same `NoInsertionContext` gap already documented for `trace/propose`/`grob override --verify`
  above blocks `propose()` itself before `verify`'s own new logic is ever reached here too — this
  fix's own pure comparison/matching logic (`desired_matches_observed`, `observed_event_matches`,
  `last_observed_value`) is unit-tested instead, and its rebuild/trace-collection machinery reuses
  the exact pipeline the `with-trace` fix above already proved against a real build.
- **`trace/verify`'s overlay patches only the request's entry file** — a proposal whose target
  grob's creating source is an `\include`d file is verified against the wrong file's copy. Inherited
  directly from `grobtrace::override_gen::verify`'s own documented scope limit.
- **`EditIntent::Range` has no CLI equivalent** (`lilyforge grob override --intent range` is
  explicitly refused, `apps/lilyforge-cli/src/cmd/grob.rs`) — the bridge itself supports it (it
  calls `grobtrace::override_gen`'s library function directly), so a Range proposal from the IDE has
  no headless equivalent yet, a real ADR-0004 CLI-equivalence gap tracked as follow-up work rather
  than silently built past.
- ~~**`page` only ever really selects the first page, for every multi-page score.**~~ **Closed**,
  same follow-up pass as the `--verify` wiring above: `groblens::model::GrobTree::apply_svg_pages`
  (new) correlates the real, 1-based page from `groblens::svg::SvgIndex` — built from this build's
  own per-page SVG files, the authoritative source the finding above already named — into every
  node's `page` field. `crates/lilybridge/src/grob.rs::build_index` calls it before building the
  per-page `SpatialIndex`/`OverlayScene` map, so `grob/query`'s `page` filter, `grob/hit-test`'s
  `page` param, and `geometry/scene`'s `page` param all key off the real value now, for every page,
  not just the first. `apps/lilyforge/src/preview/pages/PreviewPages.tsx` no longer restricts the
  Geometry Overlay to single-SVG-page builds — it mounts `GeometryOverlayLayer` per page, passing
  the same 1-based page number `handleScroll`'s own `svgArtifactIndices.indexOf(...) + 1` already
  computed for `session.scrollPosition.page`. `apps/lilyforge-cli/src/cmd/grob.rs`'s `grob query`/
  `grob inspect` gained a matching `--svg PATH` (repeatable, page order) so the CLI can correlate
  the same real page — opt-in, since most invocations of either command have no reason to care
  about page at all, and a CLI invocation carries no build-artifact list to draw it from
  automatically the way `lilybridge` does. A grob absent from the SVG output (never rendered, or a
  page whose SVG could not be read) keeps the manifest's own `0` rather than a guess, on both
  sides — the same "degrade honestly, never fabricate" rule this crate applies everywhere else.
- ~~**The Geometry Overlay's extent boxes/markers/lines cluster at the page origin instead of
  aligning with the real, rendered notes.**~~ **Closed**, found and fixed live while validating
  the page fix above against the real running app: `groblens::model::GrobTree::apply_svg_positions`
  (new, mirrors `apply_svg_pages` exactly) correlates each grob's real, rendered absolute position
  in from `SvgIndex`'s composed SVG transform — the manifest/probe alone can never supply this
  honestly (`docs/GROBLENS-PROBE.md` §4.2: the probe's raw offset slot is unresolved for most grob
  types at the hook this crate reads from). Finding this fix required a second, deeper discovery
  (`docs/GROBLENS-PROBE.md` §6.1, confirmed directly against real instrumented SVG output): the
  probe's `data-grob-*` tag sits on an *outer, untransformed* `<g>`, one or more wrapper levels
  above the actually-positioned element — `crate::svg::index::find_first_positioned_descendant`
  (new) is the fix for that half, a bounded search of the tagged element's own subtree for the
  first descendant that carries a real transform. `crates/lilybridge/src/grob.rs::build_index`
  calls `apply_svg_positions` alongside `apply_svg_pages`, from the same already-built `SvgIndex`
  — no extra parsing cost. `apps/lilyforge-cli`'s `grob query`/`grob inspect --svg` gained the same
  correlation, so `absolute-position-points`/`absolute-position-svg-units` in their own `--json`
  output are real too, not just `page`. A grob absent from the SVG output, or whose subtree has no
  positioned descendant at all, keeps the honest `(0, 0)` fallback, never a guess.

The typographic debugger's part of the `trace` domain (§3 above) has its own disclosed gaps:

- **`trace/explain` never resolves provenance-based responsibility claims** —
  `grobtrace::explain::rules::responsibility_rules` needs a `ProvenanceChain` per (grob, property)
  pair a caller already resolved; `trace/explain`'s own handler passes an empty `provenance` slice
  unconditionally. A `CollisionDto.responsible` field and a `collision.responsible-property`-shaped
  `ClaimDto` therefore never appear from this method today, even when a chain resolving one would be
  available via a separate `trace/provenance` call. Closing this needs either a second bridge round
  trip the explanation display composes itself, or a batched provenance query that has not been
  designed — left open rather than half-wired.
- **`trace/eval`/`trace/breakpoints` always run a bare top-level evaluation context** —
  `grobtrace::scheme::request::EvalContext::bare()`, matching `lilyforge grob eval`'s own current
  behaviour ("not `\include`d — evaluation runs in a bare top-level context"). `EvalContext.entry`
  (evaluating in the context of a specific score) is real capability in `grobtrace` that no bridge
  method exposes yet, inherited from the CLI's own current scope.
- **`trace/breakpoints` with a `property` set but no `grob-type`** narrows to `GrobCreated`/
  `EngraverAssigned` events only — `grobtrace::trace::TraceFilter.properties` is keyed by grob
  type, so a property name alone cannot state which type to observe it on. An honest degenerate
  case (§3 above), not a bug: the UI's own filter builder should require a grob type whenever a
  property is named, rather than silently accepting a combination that can never match anything.
- **`trace/diff`'s policy is judged fresh on every call**, never persisted — a caller wanting a
  standing regression policy for the desktop regression scenarios must resend `policy` on every
  request; no `DiffPolicy` storage exists in this crate (or `grobtrace`) yet.

### CLI equivalence, checked: the grob tools

ADR-0004 requires every domain-logic action reachable from `apps/lilyforge` to also be reachable
headlessly through `apps/lilyforge-cli`, since the bridge is a projection of library calls, not a
second implementation. Checked directly against `apps/lilyforge-cli/src/cmd/grob.rs`, method by
method:

| IDE action | Bridge method | CLI equivalent | Gap? |
|---|---|---|---|
| Click a notehead, populate the Grob Inspector | `grob/hit-test` | *(none — hit-testing is inherently a pointing-device action; `grob query`'s filters are the headless way to reach the same grobs by kind/interface/page instead)* | Not a gap — different modality, same underlying `grob/inspect` data once a `GrobId` is known. |
| Expand a grob in the tree, view its detail | `grob/inspect` | `lilyforge grob inspect --manifest <M> --id <HANDLE>` | None. |
| Filter the Grob Inspector by kind/interface/page | `grob/query` | `lilyforge grob query --manifest <M> [--type][--interface][--page][--measure][--moment]` | None. |
| Jump to source from a grob | `grob/source` | *(folded into `grob inspect`'s own output — the CLI prints the resolved source position as part of the same command, rather than as a separate subcommand)* | None — same underlying `GrobSourceMap::span_of` lookup either way. |
| Toggle a Geometry Overlay layer | `geometry/scene` | *(no CLI equivalent — rendering an overlay is inherently a visual/IDE concern)* | **Disclosed, not a defect**: `geometry/scene` only ever projects `groblens::overlay::OverlayScene`, which has no headless consumer by design — there is no text output that would represent an SVG overlay meaningfully. |
| Expand a property's provenance chain (`with-trace: false`, the default) | `trace/provenance` | `lilyforge grob why --manifest <M> --source <S> --id <HANDLE> --property <PATH>` | None — same `grobtrace::provenance::provenance` call, same `Unavailable`-trace result on both sides when no trace is supplied. |
| "Get trace evidence" (`with-trace: true`) | `trace/provenance` | `lilyforge grob why --manifest <M> --source <S> --id <HANDLE> --property <PATH> --trace <PATH>` | **A real, disclosed gap**: the CLI's `--trace` reads an already-produced trace file, but no `lilyforge` command produces one — `grobtrace::trace::collect::prepare` (the same function `lilybridge`'s own on-demand rebuild now calls) has no CLI entry point anywhere in this workspace, an open gap (outside the scope the on-demand-rebuild design was chosen for). Tracked as follow-up work, not silently built past. |
| Propose an override | `trace/propose` | `lilyforge grob override --manifest <M> --id <HANDLE> --property <PATH> --value <V> --intent <INTENT>` | `--intent range` is refused by the CLI (§8 above) — the one real, disclosed gap. Every other `EditIntentDto` variant matches. |
| Verify a proposed override | `trace/verify` | `lilyforge grob override ... --verify` | None — `grobtrace::override_gen::verify`'s real `Passed`/`Failed`/`Inconclusive` re-derivation (§8 above) lives inside `grobtrace` itself, so both surfaces get it identically, with no separate wiring on either side. Both still share the same entry-file-only limitation (§8 above). |
| Apply an override's edits to the open document | `applyProposal.ts` (local, Monaco-only) | *(none — applying a `TextEdits` to a document is a normal editor action, not domain logic; the CLI itself never writes source either, matching `override`'s own read-only, propose-and-print contract)* | Not a gap — deliberately symmetric: neither surface auto-applies. |

Two real, disclosed gaps found by this check, both recorded in §8 above: `--intent range`
(bridge-only, tracked as follow-up); and producing a trace file at all (`lilybridge`'s own on-demand
rebuild has no CLI equivalent — `lilyforge` has no command that calls
`grobtrace::trace::collect::prepare`, a gap independent of the IDE side's on-demand-rebuild design).
`--verify`'s earlier `Inconclusive`-only ceiling was closed inside `grobtrace` itself in a later
pass, so it is no longer a CLI-equivalence gap either — both surfaces get real `Passed`/`Failed` for
free. Every other action has a genuine, checked CLI counterpart.

### CLI equivalence, checked: the typographic debugger

Checked directly against `apps/lilyforge-cli/src/cmd/grob.rs`'s `CollisionsArgs`/`SpacingArgs`/
`ExplainArgs`/`EvalArgs`/`DiffArgs` — every one of these subcommands projects `grobtrace`'s own
analysis functions, and the bridge methods project the same functions, the same "bridge is a
projection, never a second implementation" rule §3 above states for the domain as a whole.

| IDE action | Bridge method | CLI equivalent | Gap? |
|---|---|---|---|
| Run collision analysis | `trace/collisions` | `lilyforge grob collisions --manifest <M> --svg <SVG>... [--page][--proximity]` | None — same `grobtrace::collision::collisions` call, same default `0.5` proximity threshold. `severity-thresholds`/`axis` have no CLI flag (the CLI has never exposed either), an open gap. |
| View horizontal spacing / line / page breaks | `trace/spacing`, `trace/break-analysis` | `lilyforge grob spacing --manifest <M> [--trace][--system][--breaks][--pages]` | None for spacing/line-breaks. `--pages` maps to `trace/break-analysis { scope: "page" }`, identically `Unsupported` for `selected` on both sides. |
| Run the explanation engine | `trace/explain` | `lilyforge grob explain --manifest <M> [--trace][--proximity][--svg]...` | **A real, disclosed gap**: the CLI's `--trace` flag is "accepted for forward compatibility" but not yet composed into `explain`'s own rules (`apps/lilyforge-cli/src/cmd/grob.rs`'s own doc comment) — the bridge method has the identical limitation for the identical reason (§8 above: no provenance is ever passed in), so the two surfaces are equivalently limited, not divergently so. |
| Evaluate a Scheme expression | `trace/eval` | `lilyforge grob eval --source <S> [--expr \| --expr-file][--timeout][--trust]` | None — both always run a bare top-level context (§8 above), both require an explicit `--trust`/`trust: true`, both default to a 10-second timeout. |
| Set a callback breakpoint | `trace/breakpoints` | *(no CLI equivalent)* | **Disclosed, not a defect**: filtering an already-collected trace by grob type/property/context/hit-count is inherently an interactive, iterative exploration — the CLI's own `grob spacing --trace`/`grob why --trace` already expose the underlying trace file for a script to filter itself with any tool it likes; a dedicated `grob breakpoints` subcommand was judged not to add real capability over that. |
| Compare two builds ("why did this break move") | `trace/diff` | `lilyforge grob diff --before <M1> --after <M2> [--tolerance][--ignore-type]...[--reflow-is-failure]` | **A real, disclosed gap in the CLI, not the bridge**: `DiffPolicyDto.allowed-additions`/`allowed-removals` have no matching `--allow-add`/`--allow-remove` CLI flag — `DiffArgs` only exposes `tolerance`/`ignore-type`/`reflow-is-failure`. The bridge method reaches strictly more of `DiffPolicy` than the CLI does today; tracked as CLI follow-up work. |
| View the Scheme console's isolation statement | `trace/platform-capability` | *(no CLI equivalent — `docs/SCHEME-DEBUGGER.md` itself is the CLI user's own reference)* | Not a gap — a CLI invocation is not an interactive session that needs a live-queried capability statement; the document already serves that role headlessly. |
| Search the workspace | `ls/workspace-search` | `lilyforge search PATTERN [PATH] [--regex][--case-sensitive]` | None for search itself. **A real, disclosed difference**: the bridge caps results at 1000 matches (`truncated: true`); the CLI has no cap at all (no live results panel to protect), so a CLI search can return more matches than the same query would show in the IDE. |
| Replace across files, with undo | `project/replace-in-files`, `project/undo-replace` | `lilyforge search PATTERN [PATH] --replace <TEXT> [--apply]`, `lilyforge search --undo [PATH]` | **A disclosed difference in mechanism, not in outcome**: the bridge remembers one pending undo in the running session's own memory (`LiveProject::pending_undo`); the CLI, a one-shot process with no session to hold that in, writes a `<file>~` backup per changed file instead (the same convention `lilyforge convert --apply` already uses) and `--undo` restores from those backups. Both are "reversible in a single action," just reversible across a process exit or not. |

Two real, disclosed gaps found by this check (`trace/explain`'s provenance limitation, and the
result cap difference for `ls/workspace-search`, both already recorded above); every other new
method has a genuine, checked CLI counterpart, or is disclosed as intentionally IDE-only with the
reasoning recorded above rather than silently built past.

### The product domains

Each is one module in `crates/lilybridge/src/dto/` and one in `crates/lilybridge/src/domain/`,
registered by its own `register_*_handlers` call alongside `register_shell_handlers` — the same
additive shape `register_grob_handlers` established, taken one step further so each domain has its
own file rather than one ever-growing list.

- **`toolchain`** — `toolchain/inventory`, `/rescan`, `/register`, `/forget`, `/label`, `/validate`,
  `/resolve`, `/bind`, `/unbind`. The Toolchain Manager. `ToolchainInventoryDto` carries what the
  CLI prints: **refused candidates**, **unresolved bindings**, the platform's own installation
  advice, and per-installation fingerprint, validation time and compatibility. `toolchain/resolve`
  is **Why this LilyPond?** — every precedence layer, in order, including the ones that said
  nothing.
- **`target`** — `target/list`, `/resolve`, `/build-many`. A target is a project, an entry point, a
  profile and an output role. `BuildTargetDto.id` is `lilyproject::target::BuildTargetId::key`'s
  string, which the session persists, the preview keys its view state on, and
  `lilyforge build --target` accepts. `target/build-many` expands a set of ids into ordinary
  `build/run` requests, so `lilybuild::scheduler` applies its own concurrency bound and coalescing
  to all of them — never a second scheduler.
- **`catalog`** — `catalog/search`, `/entry`. The version-matched builtin database. Every answer
  states the release it describes and whether that is the release asked for.
- **`artifact`** — `artifact/list`, `/clean`. Backed by **this session's build history**, never by a
  directory scan: a scan cannot say which target, profile or LilyPond produced a file, and would
  hand the frontend absolute paths the artifact-handle mechanism exists to avoid.
- **`platform`** — `platform/capabilities`, `/resolve`, `/export`. The rule this domain enforces:
  **the frontend never names an absolute path to a native action.** A client names a
  `PlatformTargetDto` — an artifact handle, a project-relative path, the output directory or the
  project root — and the backend resolves it. `platform/capabilities` is what a client asks before
  offering a control, so an action this build cannot perform is dropped or disabled rather than
  shown and silently doing nothing. `/export` writes inside the project, or to a destination the
  host approved through `ShellState::approve_destination` after the user chose it in a native
  dialog; the same rule covers `project/save-file`, `recovery/export` and the snippet export.
- **`docs`** — `docs/status`, `/search`, `/symbol`. The installed LilyPond manuals. `docs/status`
  answers "which manuals, for which release, and where", and when there are none it carries the
  paths that were looked at and the advice `lilytool` owns, so the IDE and the CLI say the same
  thing. `docs/search` ranks an index term above a title above the body text and returns `page` +
  `anchor` — one row per *section*, since in the Notation Reference a subsection is an anchor inside
  a grouped page rather than a page. `docs/symbol` is the route **Show Documentation for Symbol**
  takes: the map the manuals' own authors wrote, not a guess from a name. `indexed: false`
  distinguishes "no manuals here" from "no manual says that". The index is built once per session
  and held, keyed by the configured root and the active toolchain, so changing either opens the new
  tree on the next request — which is what makes `documentation.root`'s `immediate` class true.

  Two methods and three additive fields close it. **Two corpora**: every hit carries
  `corpus` — `lilypond` for the installed manuals, `lilyforge` for LilyForge's own manual, which is
  embedded in the binary and answers with no LilyPond documentation installed. A search naming no
  manual answers from both, LilyPond's first at equal strength; `manual: "lilyforge"` or any LilyPond
  manual's name confines it, and so does `corpus`. `page` restricts a search to one page — in-page
  find, at the granularity the index has, since the framed page is another origin with no script.
  `docs/status` adds `open-root` and `manuals`, each with its own `contents-page`.
  **`docs/section`** answers one section by `corpus` + `page` + `anchor` (through a redirect stub
  when the page is one) with its verbatim `examples` and its Internals Reference `references`, each
  resolved against the catalogue for the release the manual describes into every kind holding
  exactly that name — none for an engraver, rather than a guess. **`docs/select-root`** opens one
  of the HTML roots `status` found, or the best one for `null`, and answers with the status that
  results: a root discovery no longer finds is not reported as open. The documentation scheme
  serves LilyForge's manual under `/LilyForge/`, from memory, under the same per-response policy.
- **`manifest`** — `manifest/read`, `/write`. The structured, lossless `lilyforge.toml` editor.
  `manifest/write` re-reads the file, applies each field through the manifest's own setters, and
  merges through `toml_edit`, so comments, ordering and forward-compatible keys survive. A write
  carries the text its form was built from; a mismatch is refused rather than clobbered.

**`snippets`** — `snippets/list`, `/render`, `/validate`, `/mutate`. All four project the Rust-owned
`lilyproject::snippet` registry. `list` exposes scope, effective/shadowed state and recovery
reports; `render` returns exact insertion text and tab order; `validate` is read-only; `mutate` is a
tagged save/delete/copy/import/export operation serialised by one writer lock. Portable-file
conflicts fail before any write, and every schema root is generated into the TypeScript client. See
[SNIPPETS.md](SNIPPETS.md).

**`transform`** — `transform/catalog`, `/plan`, `/check`, `/write`, `/rollback`, `/finalize` — over
`lilyparse::transform` ([TRANSFORMATIONS.md](TRANSFORMATIONS.md); §7 there is the normative
statement of the unit, dependency, release, check and apply rules summarised here).

- **`catalog { path?, overlays? }`** returns every operation with its parameters, plus the
  note-name languages and context types a dialog offers and the `database` they come from. Given a
  project-relative `path`, the release is the one that file's compilation unit is read with; without
  one, it is the active toolchain's or the newest embedded. `null` params are accepted as `{}`.
- **`plan { path, selection, operation, entry?, overlays? }`** takes a UTF-16 selection and the
  editor's unsaved buffers as `overlays`; it gathers the compilation unit from `entry` or the first
  project entry point whose includes reach the file, and answers with `database` and exactly one of
  `plan` (summary, assumptions, per-file `changes` whose `edits` are UTF-16 ranges against the text
  named by `base-revision`, a unified diff with project-relative paths, `verification`,
  `applicable`, `unit-revisions`) and `refusal` (`kind`, `code`, `message`, `path`, `range`).
  **`unit-revisions`** `[{ path, revision }]` names every document the plan was derived from —
  edited or only read, with the revision of the exact text read, overlays included — then every
  include path the unit depends on the absence of, with an empty revision. `base-revision` is the
  text a change's edits apply to; unit revisions are what the whole plan's meaning was derived
  from. A plan must not be applied if any unit revision no longer holds.
- **`database`** (`TransformDatabaseDto`) is `{ version, requested?, source, exact, entry }`:
  `source` is `entry-directive` (the entry's `\version`), `toolchain` (the entry declares none; the
  active LilyPond's version) or `newest-embedded`; `exact: false` means the embedded database only
  approximates `requested`.
- **`check { plan: <plan params>, revisions: [{ path, base-revision }] }`** re-plans the request and
  answers `stale: true` (with the `refusal`, when re-planning refused) if the documents or bases
  differ from `revisions`. Otherwise `documents` lists, per changed file, the syntax errors of its
  planned text that its **actual base** — the overlay, the file on disk, or nothing for a created
  file — did not have. Never evidence of equivalence.
- **`write { files: [{ path, base-revision, content }], dependencies?: [{ path, revision }] }`**
  writes the files the editor does not hold as one set (`lilycore::fileset`). `dependencies` are
  the plan's `unit-revisions` for documents that are neither open in the editor nor among `files`;
  `files` may be empty, to verify dependencies only. Every base (an empty `base-revision` means the
  file must not exist) and every dependency (an empty `revision` likewise) is verified; all
  contents are staged beside their targets; everything is verified **again** immediately before
  the renames; then the files are renamed into place, with the already-replaced files restored if
  a rename fails. The answer is one of: `written` plus a `transaction` id; a `stale-base`
  `refusal` with code `transform.refused.stale-base` (a changed file) or
  `transform.refused.stale-dependency` (a dependency), whose message says whether it changed since
  planning or while the write was staged — nothing touched either way; or a `failure`
  `{ path, message, restored, unrestored }`. It is not crash-atomic, and a writer changing a target
  or dependency between the final verification and a rename is not detected
  ([TRANSFORMATIONS.md](TRANSFORMATIONS.md) §7.4).
- **`rollback { transaction }`** undoes a successful write — restoring each file that still holds
  what was written, removing created files and directories — and answers `{ restored, unrestored }`.
  **`finalize { transaction }`** releases it. A transaction is kept in memory only, for ten minutes;
  an unknown or expired id is an `invalid-request` error.

The IDE first compares every open model among the plan's changes and `unit-revisions`, sends
the rest to `write`, re-verifies its open models, then either edits them and calls `finalize` or
calls `rollback`, so neither an edit typed during the write nor a changed dependency produces a
plan applied against sources other than the previewed ones.

Four existing domains grew additively:

- **`project`** gained `project/include-graph { entry? } -> IncludeGraphDto` — one entry point's
  compilation unit *plus the navigable tree* the IDE's include navigation needs. Every node carries
  the `\include` spelling that reached it, the file that spelling is written in and its **real
  source span**, so a row is a jump target and not only a label; a node's status distinguishes a
  resolved include from one that resolved into the LilyPond data tree, one that did not resolve at
  all, the edge that closes a **cycle**, and a file already expanded elsewhere in the tree.
  `IncludeGraphDto` is both a schema root and a live method.
- **`settings`** projects `lilybridge::config::WorkbenchConfig` rather than
  `lilycore::config::CoreConfig`; `settings/set` takes a `scope`, with `null` meaning *reset at this
  scope*; `settings/schema` carries an `applies` table saying when each setting takes effect.
- **`build`**: `BuildRunParamsDto` takes a `target` and a one-build `toolchain` override; queue and
  history entries carry `target-id`, `entry-name`, `profile`, `role`, and history carries the
  `toolchain` a build actually used, with whether that was a fallback. `ToolchainDto` carries
  `fingerprint` and `validated-at-unix-ms`.
- **`trace`**: `trace/provenance` and `trace/propose` results carry `scope-note`, which states when
  the analysis covers less than a whole compilation unit or more than one could apply.

### CLI equivalence, checked: the product domains

| IDE action | Bridge method | CLI equivalent | Gap? |
|---|---|---|---|
| Open the Toolchain Manager and see what is installed | `toolchain/inventory` | `lilyforge toolchain list` | None — the same registry, and `rejected`/`unresolved` are now in both. |
| Rescan | `toolchain/rescan` | `lilyforge toolchain refresh` | None. |
| Register an installation | `toolchain/register` | `lilyforge toolchain add <PATH> [--label]` | None. |
| Forget one | `toolchain/forget` | `lilyforge toolchain forget <PATH>` | None. |
| Label one | `toolchain/label` | `lilyforge toolchain label <PATH> [LABEL]` | None. |
| Revalidate one | `toolchain/validate` | *(folded into `toolchain refresh`, which clears the cache and reprobes everything)* | Not a gap — a one-shot process has no reason to revalidate one installation and leave the rest stale. |
| **Why this LilyPond?** | `toolchain/resolve` | `lilyforge toolchain resolve [PATH] [--target]` | None — the same `lilytool::resolve::resolve`, so the two cannot tell different stories about one machine. |
| Bind / unbind a scope | `toolchain/bind`, `/unbind` | `lilyforge toolchain use`/`unset [--scope][--target]` | None — the same two files, written through the same `apply_setting` validation. |
| Pick an installation through a native picker | *(none — the IDE opens the OS dialog and then calls `toolchain/register` with what it returns)* | *(none)* | Not a gap — `ideOnlyReason`: a file dialog has no headless analogue, and the CLI takes a path as an argument. |
| Choose a build target | `target/list`, `/resolve` | `lilyforge target list [--profile]` | None — the same ids on both sides. |
| Build one target | `build/run { target, entry, profile }` | `lilyforge build --target <ID>` | None. |
| Build all targets | `target/build-many` | *(none)* | **Disclosed, not a defect**: a shell loop over `target list --json` is the headless spelling, and a dedicated subcommand would add a second scheduling story for no capability the loop lacks. |
| Browse the grob/property catalogue | `catalog/search`, `/entry` | `lilyforge catalog search\|grob\|property\|interface\|context` | None. |
| See which manuals are installed | `docs/status` | `lilyforge docs status [--root]` | None — the same discovery, the same refusal list and the same advice text, which lives in `lilytool` precisely so the two cannot drift. |
| Search the manuals | `docs/search` | `lilyforge docs search TEXT [--manual] [--limit]` | None — the same index and the same ranking. |
| Open the documentation for the symbol under the cursor | `docs/symbol` | `lilyforge docs show SYMBOL` | None for the *resolution*. Which symbol is under the cursor is the editor's question; the CLI takes it as an argument. |
| List artifacts with build provenance | `artifact/list` | `lilyforge artifact list` | **A disclosed difference in what is knowable, not in capability**: the IDE lists artifacts from its session's build history, so each row names the target, profile and LilyPond that produced it; a one-shot CLI process has no session, so it lists the *files* in the output directory and says so. `lilyforge build --json` is where a script gets real provenance. |
| Clean derived output | `artifact/clean` | `lilyforge artifact clean [--yes]` | None — both preview first. |
| Export an artifact to a chosen path | `platform/export` | `lilyforge artifact export <FILE> <DEST>` | None for the copy. The IDE's *destination* comes from a native save dialog, which has no headless analogue; the CLI takes it as an argument. |
| Reveal in the file manager, open with the default application, print | *(the application's own Tauri commands, over `platform/resolve`)* | *(none)* | Not a gap — `ideOnlyReason`: these are operating-system calls on a desktop session. Print in particular is *always* the documented external route (open with the system application and print from there), because no desktop platform exposes printing headlessly. |
| Edit `lilyforge.toml` through a form | `manifest/read`, `/write` | `lilyforge project init` (create) and any text editor (edit) | **Disclosed**: the structured editor's value is the form, the validation and the origin display, none of which a CLI reproduces; the file itself is plain TOML a script edits directly, and the losslessness guarantee is about *LilyForge* not damaging hand-written content. |
| Follow the include tree, seeing cycles and unresolved includes | `project/include-graph` | `lilyforge project includes [--entry] [--tree] [--json]` | None — the same `lilyproject::include::IncludeGraph`, so the tree, the cycles and the unresolved spellings are the same set on both sides. |
| Quick Open a file | *(none — `project/list-files`, which already existed)* | `lilyforge project files` | Not a gap — `ideOnlyReason`: the picker is a window; the file list behind it is the same method. |
| Go to Symbol in Workspace | *(none — `workspace/symbol`, over the LSP transport)* | *(none)* | Not a gap: symbol discovery is `lilyls`, which a headless caller reaches by speaking LSP to it directly rather than through a `lilyforge` subcommand. |
| Go back / forward | *(none)* | *(none)* | Not a gap — `ideOnlyReason`: a navigation history is a property of a session, and a one-shot process has been nowhere. |
| Change a setting | `settings/set { scope }` | `lilyforge config set <KEY> <VALUE> [--scope]` | None. |
| Reset a setting at one scope | `settings/set { value: null, scope }` | `lilyforge config unset <KEY> [--scope]` | None. |
| List the installed fonts for the editor font | `settings/fonts` | `lilyforge config fonts [--all]` | None — the same `lilycore::fonts` scan. |
| Draw a score's text in its own fonts | `preview/fonts` | *(none)* | Not a gap — `ideOnlyReason`: it feeds the webview's renderer; a build's files are the same with or without it. |

---

## 9. Related documents

- [ADR-0008](adr/0008-lilybridge-boundary.md) — the decision this protocol implements.
- [ARCHITECTURE.md](ARCHITECTURE.md) §3.10, §5.2, §10.
- [CONVENTIONS.md](CONVENTIONS.md) §2 — the TypeScript rules governing `packages/lilybridge-client`
  and `apps/lilyforge`, which consumes it.
- [DEPENDENCIES.md](DEPENDENCIES.md) §§3.21–3.23 — `tokio-tungstenite`, `tauri`,
  `json-schema-to-typescript`.
- `crates/lilybridge/README.md` — measured performance numbers and the machine they were measured
  on.
- [`docs/book/src/developer-guide/click-to-provenance.md`](book/src/developer-guide/click-to-provenance.md)
  — the full click → hit-test → inspect → provenance → override walkthrough, hop by hop.
