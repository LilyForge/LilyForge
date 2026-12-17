# Architecture

> **Purpose**: define the components of the LilyForge ecosystem, the dependencies permitted
> between them, and the contracts they owe each other.
> **Audience**: engineers implementing any part of LilyForge, and third parties building on it.

This document is **binding** on every implementation step. Terms are used exactly as defined in
[GLOSSARY.md](GLOSSARY.md). Decisions with genuine alternatives are recorded in the
[ADRs](adr/README.md) and referenced from here rather than re-argued.

This document defines both implemented and planned components; it is authoritative for ownership
and dependency rules, not for progress. The current implementation status is recorded in the root
[`README.md`](../README.md) and [`ROADMAP.md`](ROADMAP.md).

---

## 1. Layered view

The ecosystem is eleven Rust crates and three applications, in four layers.

| Layer | Components | Knows about |
|---|---|---|
| **Foundations** | `lilycore`, `lilytool`, `lilyfixtures` | Nothing above them |
| **Domain** | `lilyproject`, `lilybuild`, `lilyparse`, `lilyplay` | Foundations |
| **Services** | `lilyls`, `groblens`, `grobtrace` | Domain, Foundations |
| **Boundary and applications** | `lilybridge`, `apps/*` | Everything below |

The layering is not decorative. It is what makes the CLI able to exercise every feature without a
GUI, what makes the language server usable in editors we have never heard of, and what allows a
third party to depend on `lilyparse` alone.

---

## 2. Dependency graph

```mermaid
graph BT
    subgraph Foundations
        lilycore[lilycore]
        lilytool[lilytool]
        lilyfixtures[lilyfixtures]
    end

    subgraph Domain
        lilyproject[lilyproject]
        lilybuild[lilybuild]
        lilyparse[lilyparse]
        lilyplay[lilyplay]
    end

    subgraph Services
        lilyls[lilyls]
        groblens[groblens]
        grobtrace[grobtrace]
    end

    subgraph Boundary
        lilybridge[lilybridge]
    end

    subgraph Applications
        ide["apps/lilyforge"]
        lsp["apps/lilyls-server"]
        cli["apps/lilyforge-cli"]
    end

    lilytool --> lilycore
    lilyfixtures --> lilycore

    lilyproject --> lilycore
    lilyproject --> lilytool
    lilyproject --> lilyparse
    lilybuild --> lilycore
    lilybuild --> lilytool
    lilybuild --> lilyproject
    lilyparse --> lilycore

    lilyls --> lilycore
    lilyls --> lilyparse
    lilyls --> lilybuild
    lilyls --> lilyproject

    groblens --> lilycore
    groblens --> lilytool
    groblens --> lilybuild

    grobtrace --> lilycore
    grobtrace --> lilybuild
    grobtrace --> lilyparse
    grobtrace --> groblens

    lilybridge --> lilycore
    lilybridge --> lilyproject
    lilybridge --> lilybuild
    lilybridge --> groblens
    lilybridge --> grobtrace
    lilybridge --> lilyplay

    ide --> lilybridge
    ide --> lilyls
    lsp --> lilyls
    cli --> lilybridge
    cli --> lilyls
    cli --> grobtrace
    cli --> lilyplay
```

Arrows point from dependant to dependency. `lilyfixtures` is additionally a `dev-dependency` of
most crates; those edges are omitted for legibility.

### 2.1 Dependency rules

These are checked mechanically in CI, not left to reviewer vigilance.

1. **The graph is acyclic.** No exceptions, no "temporary" cycles.
2. **A crate may depend only on crates in its own layer or below.** A Foundations crate that needs
   something from Domain indicates a misplaced responsibility, not a missing dependency.
3. **`lilyparse` must not depend on `lilybuild`.** This is the load-bearing rule of the whole
   graph and the reason `lilytool` exists as a separate crate. `lilyparse` understands source
   text; `lilybuild` runs an external compiler. Both need to know where LilyPond is and what it
   supports, so that knowledge lives in `lilytool` beneath them both. Merging `lilytool` into
   `lilybuild` — the obvious simplification — would force `lilyparse` to depend on a process
   manager in order to read a Scheme file, and would drag the entire build pipeline into the
   dependency closure of anyone who wants only a parser. The two crates meet in `lilyls`, which
   is the correct place for them to meet.
4. **Applications are leaves.** Nothing depends on an application. Anything in an application that
   another component would want belongs in a crate.
5. **`lilybridge` is the only boundary between Rust and TypeScript.** No other crate knows that a
   frontend exists. See [ADR-0008](adr/0008-lilybridge-boundary.md).
6. **`lilyfixtures` is never a runtime dependency.** It appears only under `[dev-dependencies]`.

---

## 3. Per-crate charters

Each charter states one responsibility, what the component explicitly does not own, its principal
public types, and its dependencies. A component that cannot be described this briefly has the
wrong boundary.

### 3.1 `lilycore` — shared foundations

**Owns**: the vocabulary types every other crate needs, so that they are defined once. Error
conventions, typed identifiers, source positions, the unified **Diagnostic** model, cooperative
cancellation, text handling (rope, line index, offset conversions across UTF-8/UTF-16/UTF-32),
the virtual file system with unsaved-buffer overlays and file watching, layered typed
configuration, and `tracing` setup with path redaction.

**Does not own**: anything about LilyPond. `lilycore` does not know what a grob is. If a type
mentions music, it is in the wrong crate.

**Principal types**: `Diagnostic`, `Severity`, `DiagnosticCode`, `Span`, `FileId`,
`CancellationToken`, `Rope`, `LineIndex`, `Vfs`, `Config`.

**Depends on**: nothing in the ecosystem.

### 3.2 `lilytool` — toolchain discovery

**Owns**: finding LilyPond installations and establishing facts about them — binary path, version,
Guile version, resolved data tree, capability probing of supported backends and `-d` options,
discovery of `convert-ly`, a registry of several versions, and caching of these results.

**Does not own**: running builds. `lilytool` may execute `lilypond` to *ask it questions*; it never
compiles a score.

**Principal types**: `Toolchain`, `ToolchainId`, `ToolchainRegistry`, `LilyVersion`,
`Capabilities`.

**Depends on**: `lilycore`.

### 3.3 `lilyfixtures` — test corpus and harness

**Owns**: the shared corpus of `.ly` fixtures — minimal files, exotic syntax, markup, lyrics,
chord mode, embedded Scheme, files with expected errors, large real scores — categorised and
addressable by name, plus the harness for tests requiring a real LilyPond.

**Does not own**: the tests themselves, which live with the code they test.

**Principal types**: `Fixture`, `FixtureSet`, `requires_lilypond()`.

**Depends on**: `lilycore`. A dev-dependency only.

### 3.4 `lilyproject` — projects and workspaces

**Owns**: the project domain model, the `lilyforge.toml` manifest with tolerant parsing and
positional diagnostics, manifest-less operation on plain folders, workspace scanning with
`.gitignore` awareness, the **include graph** with LilyPond's resolution order and cycle
detection, entry-point inference, an incrementally maintained index driven by VFS events,
persisted session state, project templates, and read-only VCS status.
It also owns the versioned snippet registry: builtin/user/workspace/project precedence, portable
validation, atomic persistence and corrupt-file recovery; and project generation from a versioned
instrumentation specification — validation, readable multi-file source, and creation that writes
every file or none (`docs/PROJECT-GENERATION.md`).

**Does not own**: compiling anything, and parsing LilyPond beyond what is needed to find
`\include` and `\version`.

**Principal types**: `Workspace`, `Project`, `ProjectFile`, `EntryPoint`, `CompilationUnit`,
`IncludeGraph`, `Manifest`, `SnippetRegistry`, `SnippetFile`, `EnsembleSpec`, `GeneratedProject`.

**Depends on**: `lilycore`, `lilytool`.

### 3.5 `lilybuild` — compilation and artifacts

**Owns**: invoking LilyPond as an external process and everything that follows from that. Command
line construction with options validated against `lilytool` capabilities; asynchronous process
management with streaming output capture, timeouts and process-tree termination; parsing LilyPond
output into **Diagnostic** values, including Guile backtraces and locale-independent handling; the
content-addressed artifact cache; the scheduler with debounce, coalescing and cancellation of
superseded builds; watch mode; fast preview builds; **point and click** with unit normalisation of
[textedit URIs](GLOSSARY.md#textedit-uri); the trust policy and resource limits for executing
untrusted Scheme; and `convert-ly` integration.

**Does not own**: understanding the source it compiles. `lilybuild` never parses LilyPond syntax;
that is `lilyparse`.

**Principal types**: `BuildRequest`, `BuildProfile`, `BuildOutcome`, `Artifact`, `ArtifactStore`,
`BuildCacheKey`, `Scheduler`, `SourceMapEntry`.

**Depends on**: `lilycore`, `lilytool`, `lilyproject`.

### 3.6 `lilyparse` — language front end

**Owns**: everything derived from source text without running LilyPond. The mode-stack lexer; the
**lossless CST** ([ADR-0001](adr/0001-lossless-cst.md)); the recursive-descent parser with error
recovery; incremental reparsing; the typed AST layer; the builtin database extracted from a real
installation; the semantic model — symbol tables, statically inferred context tree, tracking of
`\override`/`\set`/`\tweak`/`\revert` with real scope and source site; exact-rational musical time;
the cross-file index; static diagnostics; and the canonical formatter. The incremental query
engine ([ADR-0003](adr/0003-incremental-query-engine.md)) lives here.

**Does not own**: running LilyPond, and any claim about what a score *looks like*. `lilyparse`
knows what the source says, never what it renders to.

**Principal types**: `SyntaxNode`, `SyntaxKind`, `Parse`, `AnalysisHost`, `Snapshot`,
`ContextTree`, `OverrideSite`, `BuiltinDb`.

**Depends on**: `lilycore` only (an earlier draft of this section also named `lilytool`): lexing and
tree construction consume a `lilycore::text::Text` value already in memory and never touch a
LilyPond installation, so `lilytool`'s toolchain discovery has no use here.
`docs/LILYPOND-GRAMMAR.md` is written against a real LilyPond only as an offline, development-time
verification oracle (§12.3's precedent for this kind of correction), never as a runtime dependency.

### 3.6a `lilyplay` — MIDI proofreading playback

**Owns**: reading a MIDI artifact within explicit limits; its exact timeline (tempo, meter, chase
state); the backend-neutral transport; the asset-free proofreading voice and SoundFont synthesis;
the audio-device and MIDI-port backends and the session that owns one; the performance trace's
format and the evidence-based mapping between what sounds and the source that wrote it.

**Does not own**: producing the MIDI or the trace (LilyPond, through `lilybuild`); deciding which
artifact is current or stale (`lilybridge`, which knows builds and buffers); presenting anything.
It is a proofreading aid under [NON-GOALS.md](NON-GOALS.md) §4.

**Depends on**: nothing in the workspace. Its core has no platform code; `native` adds `cpal` and
`midir`, `soundfont` adds `rustysynth`. A crate of its own so that nothing that only parses, builds
or serves the language links an audio stack — [ADR-0012](adr/0012-midi-proofreading-playback.md).

**Contracts**: no `unsafe`; nothing on a real-time path allocates, locks, logs or performs I/O,
measured by `tests/realtime.rs`; tick-to-time conversion and playheads are exact; following never
reports a position its evidence does not support.

### 3.7 `lilyls` — language server

**Owns**: the Language Server Protocol implementation as a library — lifecycle, capability and
position-encoding negotiation, document synchronisation onto the VFS overlay, merging of static
and compiler diagnostics with deduplication and correct attribution across `\include` boundaries,
completion, hover, navigation, semantic tokens, formatting, code actions, rename, and the
namespaced `lilyforge/*` protocol extensions that degrade cleanly for generic clients.

**Does not own**: transport. The library is transport-agnostic; `apps/lilyls-server` supplies
stdio and the IDE supplies `lilybridge`.

**Principal types**: `LanguageServer`, `ServerCapabilities`, `LilyForgeExtensions`.

**Depends on**: `lilycore`, `lilyparse`, `lilybuild`, `lilyproject`. This is the crate where the
parse side and the build side meet, by design.

### 3.8 `groblens` — grob and geometry inspector

**Owns**: making grobs observable. The Scheme **probe** and its injection into builds
([ADR-0006](adr/0006-scheme-probe.md)); the streaming manifest parser; SVG parsing and indexing
with nested transforms; correlation of SVG elements to grobs via
[`output-attributes`](GLOSSARY.md#output-attributes); the geometry engine with its coordinate
spaces, extents, parent chains and skylines; the grob model with distinct X and Y parentage and
broken spanners; spatial hit-testing; the renderer-independent overlay model; the bidirectional
source map; and property snapshots classified against builtin defaults.

**Does not own**: explaining *why* a property has its value — that is `grobtrace` — and drawing
anything.

**Principal types**: `Manifest`, `GrobId`, `GrobNode`, `SvgIndex`, `Skyline`, `Extent`,
`OverlayScene`, `OverlayPrimitive`, `PropertySnapshot`.

**Depends on**: `lilycore`, `lilytool`, `lilybuild`.

### 3.9 `grobtrace` — debugger and provenance

**Owns**: explanation. Trace event collection with filtering; **property provenance**, joining
runtime trace with `lilyparse`'s static semantic model; the Override Generator; collision analysis
over skylines with classification and severity; spacing, line-breaking and page-breaking analysis;
Scheme evaluation via a **dedicated** LilyPond process, spawned fresh per request — real process
isolation, per ADR-0009, but never described as "sandboxed" without naming exactly which boundary
is real and which is aspirational (`docs/SCHEME-DEBUGGER.md`); and the explanation engine that
turns measured data into prose.

**Does not own**: measurement. Geometry comes from `groblens`; `grobtrace` interprets it. Extending
the Scheme probe itself (a new collection point, e.g. a non-forcing extent/offset read) is
`groblens`'s own work, not this crate's, even where `grobtrace`'s own analyses are limited by the
probe's current placeholder geometry (`docs/GROBLENS-PROBE.md` §4.1–§4.2; `docs/GROBTRACE.md` §6).

**Hard rule**: the explanation engine states no cause that is not supported by collected data. An
explanation with no evidence behind it is a bug of the most damaging kind, because it is
convincing. Mechanically enforced: a causal `Claim` cannot be constructed with empty evidence
through the public API (`docs/EXPLANATIONS.md`).

**Principal types**: `TraceEvent`, `ProvenanceChain`, `OverrideProposal`, `Collision`,
`SpacingAnalysis`, `BreakAnalysis`, `SchemeValue`, `Claim`, `Explanation`, `GeometryDiff`.

**Depends on**: `lilycore`, `lilybuild`, `lilyparse`, `groblens`.

### 3.10 `lilybridge` — the Rust↔TypeScript boundary

**Owns**: the wire protocol. Request/response/event envelopes, correlation, a uniform error model,
cancellation semantics, streaming and progress, versioning rules; the shared DTOs for every domain
with **JSON Schema generated from the Rust types** and TypeScript generated and drift-checked in
CI; transports (Tauri IPC, stdio, optional WebSocket); and a typed event bus with filtered
subscriptions, backpressure and coalescing.

**Does not own**: domain logic. A DTO is a projection of a domain type, never a place where a
decision is made.

**Principal types**: `Envelope`, `Request`, `Response`, `Event`, `ProtocolVersion`, `EventBus`.

**Depends on**: `lilycore`, `lilyproject`, `lilybuild`, `groblens`, `grobtrace`.

### 3.11 `apps/lilyforge` — desktop IDE

**Owns**: presentation and interaction. The Tauri v2 shell, the React/TypeScript frontend, Monaco
integration, dockable panels, the SVG preview with page virtualisation, and the user interfaces
for the Grob Inspector, geometry overlays, property provenance, the Override Generator and the
debugger panels.

**Does not own**: any decision. Every computation happens in Rust
([ADR-0004](adr/0004-logic-in-rust.md)). The frontend formats values for display and draws
[overlay primitives](GLOSSARY.md#overlay-primitive-lilyforge-term) it is handed; it does not
compute geometry, does not decide what a property means, and does not construct LilyPond source.

**Depends on**: `lilybridge`, `lilyls`.

### 3.12 `apps/lilyls-server` — standalone language server

**Owns**: a binary wrapping `lilyls` over stdio, plus reference configurations for third-party
editors.

**Does not own**: any feature. If a capability exists here and not in the `lilyls` library, it is
in the wrong place.

**Depends on**: `lilyls`.

### 3.13 `apps/lilyforge-cli` — headless CLI

**Owns**: a command-line surface over every crate, with human-readable and `--json` output and
normalised exit codes.

This application is the **enforcement mechanism** for [ADR-0004](adr/0004-logic-in-rust.md). Every
capability the ecosystem has is exposed through it headlessly, as a subcommand. A feature that
cannot be driven from the CLI has logic in the GUI, and that is a defect.

**Depends on**: `lilybridge`, `lilyls`, `grobtrace` and, transitively, everything else.

---

## 4. Architectural contracts

Five rules that every crate honours, cited by number throughout the codebase.

**AC-1 — One entry type per crate.** Each crate exposes a single documented entry type, or a small
named set of them, listed in its charter above. Everything else is `pub(crate)` unless it is part
of the documented contract.

**AC-2 — Shared vocabulary types.** Cross-crate communication uses `lilycore` types —
`Diagnostic`, `Span`, `FileId`, `CancellationToken` — never crate-local re-inventions of them. A
crate that defines its own span type has created a conversion burden for everyone downstream.

**AC-3 — Cancellation and progress.** Every long-running operation accepts a `CancellationToken`
and reports progress through a caller-supplied sink. Cancellation is cooperative and is checked at
points documented in the operation's rustdoc.

**AC-4 — Typed errors, no control-flow panics.** Every fallible public function returns a typed
error. No crate panics as a control-flow mechanism. A panic in LilyForge means a bug in LilyForge.

**AC-5 — Honest blocking.** No crate blocks a thread on I/O inside a function documented as
synchronous without saying so in its rustdoc. Async functions do not perform CPU-bound work on the
executor.

---

## 5. Data flow walkthroughs

These three journeys are the test of the design. Each names every component it passes through and
every type it carries. None requires a dependency that section 2.1 forbids.

### 5.1 A keystroke produces an updated diagnostic

1. **`apps/lilyforge`** — the user types. Monaco emits a content change. The frontend forwards it
   verbatim; it computes nothing.
2. **`lilybridge`** — the change crosses the boundary as a `DidChangeTextDocument` DTO carrying
   the document URI, version and range edits.
3. **`lilyls`** — receives the change, applies it to the VFS overlay, and debounces.
4. **`lilycore::vfs`** — records the new buffer content; `lilycore::text` converts Monaco's UTF-16
   positions to internal UTF-8 offsets. This conversion happens **here and nowhere else**.
5. **`lilyparse`** — the `AnalysisHost` receives the edit and invalidates the affected queries.
   Incremental reparsing reuses untouched green subtrees and produces a new `Parse` with a
   `SyntaxNode` tree; error recovery guarantees a tree even for malformed input.
6. **`lilyparse`** — semantic queries recompute over a `Snapshot`: symbol resolution, context tree
   inference, override tracking. Static analysis yields `Diagnostic` values with stable
   `DiagnosticCode`s. If the user types again mid-flight, the `CancellationToken` aborts this work
   (AC-3).
7. **`lilyls`** — merges these with any diagnostics retained from the last real build
   (`lilybuild`), deduplicates, and re-attributes diagnostics raised in `\include`d files to the
   file that actually contains the offending span.
8. **`lilybridge`** — publishes a `PublishDiagnostics` event over the event bus.
9. **`apps/lilyforge`** — maps `Diagnostic` values onto Monaco markers and Problems-panel rows.

**Dependencies used**: `lilyls → lilyparse`, `lilyls → lilybuild`, `lilyparse → lilycore`. All
downward. Note that no build ran: static diagnostics are available without invoking LilyPond, which
is what makes them fast enough for a keystroke.

### 5.2 A build request produces a rendered SVG preview

1. **`apps/lilyforge`** — the user saves, or presses Build. A `BuildRequest` DTO crosses
   `lilybridge`.
2. **`lilyproject`** — resolves the target: which `EntryPoint`, which `CompilationUnit`, the
   transitive `\include` closure from the `IncludeGraph`.
3. **`lilytool`** — supplies the selected `Toolchain` and its `Capabilities`.
4. **`lilybuild`** — resolves the `BuildProfile` into a command line, validating each `-d` option
   against those `Capabilities` so an unsupported flag is a typed error rather than an obscure
   LilyPond failure. The preview profile selects the SVG backend
   ([ADR-0007](adr/0007-svg-primary-backend.md)).
5. **`lilybuild`** — computes the `BuildCacheKey` over the include closure, the LilyPond version
   and the arguments. On a hit, the stored `Artifact` set is returned and steps 6–8 are skipped.
6. **`lilybuild`** — the scheduler debounces, coalesces requests for the same target and cancels
   superseded builds, then spawns `lilypond` out of process
   ([ADR-0009](adr/0009-out-of-process-lilypond.md)) under the project's trust policy and resource
   limits. Progress flows to the caller's sink (AC-3).
7. **`lilybuild`** — stdout and stderr are consumed line by line and parsed into `Diagnostic`
   values with `LC_ALL` forced so that parsing does not depend on the user's locale. A non-zero
   exit is a normal `BuildOutcome`, modelled as data, not an error condition.
8. **`lilybuild`** — SVG output and logs are stored as `Artifact`s under the cache key.
   `textedit:` URIs are parsed and unit-normalised into `SourceMapEntry` values, converting
   LilyPond's byte offsets to the editor's encoding.
9. **`lilybridge`** — emits a build-completed event carrying artifact handles, not bytes; the SVG
   payload is fetched separately so a large score does not block the event bus.
10. **`apps/lilyforge`** — renders the SVG with page virtualisation, preserving scroll position and
    zoom.

**Dependencies used**: `lilybuild → lilyproject → lilytool → lilycore`. All downward. `lilyparse`
is not involved, which is precisely the separation rule 2.1(3) protects.

### 5.3 A click on a notehead produces a property provenance chain

This is the journey the whole ecosystem exists to make possible, so it is traced in full.

1. **`apps/lilyforge`** — the user clicks in the preview. The frontend sends viewport coordinates.
   It does not hit-test, because it has no geometry model.
2. **`lilybridge`** — a hit-test request carrying page, system and coordinates.
3. **`groblens`** — converts the viewport point through the coordinate chain (screen pixels → SVG
   user units → points → [staff spaces](GLOSSARY.md#staff-space)) and queries its R-tree spatial
   index for candidate grobs, returning `GrobId`s ranked by containment. The correlation is
   possible because the [probe](GLOSSARY.md#probe-lilyforge-term) wrote each grob's id into
   [`output-attributes`](GLOSSARY.md#output-attributes), which the SVG backend emitted as a `<g>`
   attribute.
4. **`groblens`** — assembles the `GrobNode`: type, interfaces, causing engraver, system and page,
   geometry, distinct X-parent and Y-parent chains, and the `PropertySnapshot` with each value
   classified against the `BuiltinDb` default.
5. **`grobtrace`** — for the property the user expands, builds the `ProvenanceChain`. This is the
   join:
   - the **runtime** side comes from `groblens`'s manifest and trace events — the observed value,
     the callbacks that ran, the engraver that assigned it;
   - the **static** side comes from `lilyparse`'s semantic model — every `OverrideSite` whose
     property path and inferred context scope could affect this grob, each with its
     `FileId` and `Span`.
   `grobtrace` orders the contributions, states which one won, and states why the others did not.
6. **`grobtrace`** — if the user then requests a change, produces an `OverrideProposal`: the
   minimal correct form, the context it must be issued in, the insertion point computed via
   `lilyparse`, and a diff. Verification recompiles and confirms the effect.
7. **`lilybridge`** — the chain and the proposal cross as DTOs.
8. **`apps/lilyforge`** — displays the chain, with each link jumping to its `file:line`, and shows
   the proposal's diff before insertion.

**Dependencies used**: `grobtrace → groblens → lilybuild` and `grobtrace → lilyparse`. All
downward, and no cycle: `groblens` does not know about `lilyparse`, and `lilyparse` does not know
about either. The join happens only in `grobtrace`, which is why that crate sits at the top of the
Services layer.

**What this walkthrough proves and what it does not.** It proves the dependency graph supports the
project's defining feature without a forbidden edge. It does not prove the feature is achievable —
that depends entirely on the probe invariant in [ADR-0006](adr/0006-scheme-probe.md), which is the
project's principal technical risk.

---

## 6. Data models

Specified here as concepts. The Rust definitions belong to the crates that own them.

### 6.1 Diagnostic

**One** representation of a problem, whatever produced it: the parser, semantic analysis, or the
LilyPond compiler. A consumer must never need to know the origin in order to display it.

Conceptual fields: **severity**; a **stable code** ([diagnostic
code](GLOSSARY.md#diagnostic-code-lilyforge-term)); a **primary span** identifying file and range;
**related spans** each with its own message, for "defined here" and "conflicting override there";
an optional **suggested fix** as a concrete edit; and the **source component** that raised it, for
filtering only.

Owned by `lilycore`; the code catalogue by `lilyparse` (`docs/DIAGNOSTICS.md`).

### 6.2 Span and FileId

A position is a `FileId` plus a byte range into that file's content. `FileId` is opaque and stable
within a session; paths are resolved through the VFS, never compared as strings.

Two consequences matter across the ecosystem. First, a position inside an `\include`d file is a
span in *that* file, never an offset into a conceptually concatenated compilation unit; the
mapping from LilyPond's own reporting to the right file is `lilybuild`'s responsibility. Second,
byte ranges are internal; every conversion to line/column or to UTF-16 for LSP and Monaco happens
in `lilycore::text`, at the boundary, once. See the warning under
[textedit URI](GLOSSARY.md#textedit-uri).

### 6.3 Grob identity — resolved

To keep a user's selection alive across a rebuild, a grob needs a name that survives recompilation.
Resolved as `groblens::manifest::GrobId`:

```rust
pub struct GrobId {
    pub grob_type: String,        // e.g. "NoteHead"
    pub context_path: Vec<String>, // e.g. ["Voice=one", "Staff", "Score"]; UNATTACHED_CONTEXT alone
                                    // when the probe could not attach a grob to a context
    pub moment: ProbeMoment,       // main+grace, from a grob's own `when` — never `measurePosition`
    pub ordinal: u32,              // disambiguates siblings sharing every other field
    pub piece: Option<u32>,        // which broken fragment of a spanner; None if never broken
}
```

The six constraints this section originally fixed, and how each is satisfied:

1. **Stable across a rebuild that did not change the grob.** `context_path` and `moment` are both
   derived from musical structure, never from where source text happens to sit.
2. **Robust to byte-offset shifts.** Nothing in `GrobId` is a byte offset.
3. **One-to-many aware.** A broken [spanner](GLOSSARY.md#spanner)'s pieces share every field but
   `piece`; `GrobId::same_logical_grob` is the query "is this the same logical object."
4. **Cheap for the probe to compute.** Every field is read from data the probe already holds
   during traversal — no extra lookup.
5. **Expressible in an SVG attribute value.** One `data-grob-*` attribute per field
   (`data-grob-type`, `data-grob-ctx`, `data-grob-moment`, `data-grob-ordinal`, `data-grob-piece`),
   never one packed string.
6. **Degrading honestly.** A grob the probe cannot attach to a context gets
   `context_path = ["(unattached)"]` (`UNATTACHED_CONTEXT`), never a fabricated context — see
   `docs/GROBLENS-PROBE.md` §2.1 for exactly which grob kinds this affects and why.

**Full evidence, including three collection points the mechanism had to drop to preserve ADR-0006's
invariant**: `docs/GROBLENS-PROBE.md`.

### 6.4 Provenance chain

The ordered list of contributions to one property of one grob, each carrying its kind (grob
description default, `\override`, `\tweak`, `\set`, callback, engraver assignment), its value, its
source location where one exists, and its context scope. The chain records which contribution won.

Because [`\revert`](GLOSSARY.md#revert) restores the *previous* override rather than the default,
the chain is a stack, not a single winner with a list of also-rans.

---

## 7. The probe is architecture

`crates/groblens/probe/*.scm` is not an implementation detail of `groblens`. It is a first-class,
versioned, separately licensed, independently tested component of the ecosystem, and it is the
only part of LilyForge that runs inside LilyPond's own Guile interpreter.

Consequences that hold at the architectural level:

- It is licensed `GPL-3.0-or-later` while the Rust crates are `MIT OR Apache-2.0`. See
  [LICENSING.md](LICENSING.md) and [ADR-0010](adr/0010-licensing-split.md).
- Its non-negotiable invariant — an instrumented build produces byte-identical layout to an
  uninstrumented one — is an architectural constraint, not a quality target. If it fails, the
  Services layer must be redesigned. See [ADR-0006](adr/0006-scheme-probe.md).
- It is versioned against LilyPond versions and tested against each supported one.
- Its failure is survivable: if the probe cannot load or errors, the build still produces its
  normal output and inspection features report themselves unavailable.

---

## 8. Concurrency model

- **Async runtime**: `tokio` for I/O-bound work — process management, LSP transport, file watching,
  used consistently throughout.
- **CPU-bound work** — parsing, geometry, indexing, hashing — runs on a blocking pool or `rayon`,
  **never on the async executor**. `lilycore` provides the mechanism.
- **Cancellation is cooperative and pervasive.** Every operation that can take longer than a frame
  is cancellable, and its rustdoc documents where cancellation is checked (AC-3).
- **Supersession uses identity, never time.** Document versions, project/search generations and
  build target identities reject late results even when cooperative cancellation loses the race.
  One active build identity owns one task, one cancellation token and one process tree; duplicate
  requests join that ownership rather than spawning untracked work.
- **Snapshots over locks.** The analysis layer serves concurrent readers from immutable
  snapshots. No lock is held across an await point.
- **The GUI thread never computes.** All work is dispatched to the Rust backend.

---

## 9. Performance doctrine

Numbers belong in `docs/PERFORMANCE.md`; the doctrine binds everywhere.

- Interactive operations have **latency budgets stated as numbers**, and a budget without a
  measurement is not a budget.
- **Optimisation is driven by profiles, never by speculation.** No change may introduce a complex
  optimisation without a measurement that justifies it, and no change may claim a performance
  property it has not measured.
- **Large scores are the normal case.** The design target is a 200-page orchestral score, not a
  four-bar example.
- **Memory has ceilings.** Exceeding a declared ceiling is a bug, not a characteristic. Frontend
  artifact promises and closed-tab/model history are explicitly bounded, and preview pages remain
  virtualised.
- **Only stable measurements gate CI.** Parser/LSP contracts, generated-project indexing/search,
  build ownership, virtualisation invariants, retained-object assertions and bundle bytes are
  deterministic gates. Real-webview frame timing, process RSS and idle CPU stay reported manual
  evidence until a platform harness proves sufficiently repeatable.

---

## 10. Extension points

LilyForge is infrastructure, so these are contracts, not conveniences.
[COMPATIBILITY.md](COMPATIBILITY.md) says which of them are stable, and what a version may change.

**The crates as libraries.** For tool builders who want a LilyPond parser, a project model or a
build driver without the IDE. *Stability*: provisional until 1.0, under the product's single
version.

**`apps/lilyls-server`.** For any LSP-capable editor; standard LSP works with no knowledge of
LilyForge. *Stability*: LSP as specified, with the `lilyforge/*` extensions versioned and optional.

**`apps/lilyforge-cli`.** For scripting, CI and automation, with `--json` output on every
subcommand. *Stability*: normalised exit codes; JSON shapes versioned with the product.

**The `lilybridge` protocol.** For alternative frontends, over stdio or WebSocket. *Stability*: a
versioned envelope, negotiated at handshake.

**The probe manifest format.** For anyone wanting grob data out of their own LilyPond builds.
*Stability*: a versioned format with a published schema.

The `lilyforge/*` LSP extensions **degrade cleanly**: a generic client that does not know them
sees a conforming language server, never an error.

---

## 11. Threat model summary

**The central security fact of this project: LilyPond executes arbitrary Guile Scheme found in the
source file.** A `.ly` file is not data. It is a program, with the full authority of the user who
compiles it — filesystem access, process spawning, network access.

This is not a LilyPond defect; it is what makes [music functions](GLOSSARY.md#music-function)
possible. But it means that opening a downloaded score in LilyForge and pressing Build is
equivalent to running a downloaded script.

Consequences at the architectural level:

1. **Building is a privileged action, and its trust status is explicit.** A project carries a trust
   decision; building an untrusted project warns before it runs, in terms a musician understands.
2. **LilyPond runs out of process** ([ADR-0009](adr/0009-out-of-process-lilypond.md)), in an
   isolated working directory, under resource limits, with a timeout, and with its process tree
   killable.
3. **`lilyparse` never executes anything.** A file can be opened, parsed, highlighted, indexed and
   navigated with zero execution risk. This is a security property of the parse/build split, in
   addition to a performance one.
4. **The Scheme debugger** in `grobtrace` evaluates user expressions in a dedicated sandboxed
   process with a mandatory timeout, never in a build the user did not initiate.
5. **The frontend is hardened**: restrictive Tauri allowlist and CSP, no remote code loading,
   no CDN dependencies.

Mitigations are implemented in `lilybuild` and documented in
[`docs/SECURITY-BUILD.md`](SECURITY-BUILD.md). [`SECURITY.md`](../SECURITY.md) says how to report a
vulnerability.

---

## 12. Notes from the implementation path

These record decisions taken while turning the architecture above into a workspace, so that a later
reader does not read an absence as an oversight.

### 12.1 Where the layer policy lives

The rules in §2.1 are declared machine-readably in **`layers.toml` at the repository root**, and
enforced by `cargo xtask check-layers` in CI. That file is the single source of truth for the
rule; this document explains it, `layers.toml` defines it. Changing one without the other is a
defect, and the check will usually catch it.

`layers.toml` splits the fourth layer of §1 into two ranks, `boundary` and `applications`. This is
a refinement, not a change: rule 2.1(4) — applications are leaves — is a statement about their
relative rank, and a single combined layer would mechanically permit `lilybridge` to depend on an
application. The split adds a prohibition and removes none.

The file also carries what the rank rule alone cannot express: the exemption that lets
`lilyfixtures` be a dev-dependency of any crate at any rank (2.1(6)), and the explicit prohibition
of `lilyparse` → `lilybuild` (2.1(3)), whose full reasoning is reproduced in the violation message
so that whoever hits the rule gets the argument rather than a rule number.

`xtask` is excluded from the layered architecture: it is build automation, it is never published,
and the check verifies that it depends on no crate in the ecosystem.

### 12.2 `apps/lilyforge` became a workspace member together with Node

The desktop IDE of §3.11 exists as a directory containing only a `README.md`. It is **deliberately
absent** from `members` in the root `Cargo.toml`.

A Tauri application cannot build without a Node toolchain. Listing it as a member would make
`cargo build --workspace` fail on any machine without Node, so everyone working on the parser, the
language server or the build pipeline would need the frontend toolchain to compile the code they
are actually changing. The requirement that the workspace build from a clean checkout with only
Rust installed is worth more than one manifest listing every directory.

It was added to `members` at the same time as Node was added to the prerequisites and to the CI
pipeline, and not before: until then, its absence was intentional.

---

### 12.3 The one conditional permission in the layer policy

Rule 2.1(6) says `lilyfixtures` appears only under `[dev-dependencies]`, and
`cargo xtask check-layers` enforces it. `lilyforge fixtures list|verify` needs the corpus at run
time. The two conflict as written.

The resolution asks what 2.1(6) protects, which is that **test support never reaches a shipped
artefact**. An optional dependency outside the default feature set does not reach one: a plain
`cargo build` produces a `lilyforge` with no fixture code in it, and `--features fixtures` is what a
contributor working in a checkout builds. That is not a technicality — the corpus is located
relative
to the workspace root, so a shipped binary carrying the command would offer something that could
never work.

`layers.toml` therefore has one `[[permitted]]` rule, for `lilyforge-cli` → `lilyfixtures`, with
`requires_optional = true`. The check refuses the edge the moment the dependency stops being
optional or a default feature turns it on, and it permits nothing else: no other crate may depend on
`lilyfixtures` at run time, optionally or otherwise. The full reasoning is in `layers.toml`, where
the rule is, and it is summarised in `docs/CLI.md` §4.4.

Rule 2.1(6) above is unchanged, and this is the only exception to it.

---

## 13. Related documents

- [VISION.md](VISION.md) — why this project exists.
- [NON-GOALS.md](NON-GOALS.md) — what it will not do.
- [GLOSSARY.md](GLOSSARY.md) — the vocabulary used above.
- [adr/README.md](adr/README.md) — the decisions behind this architecture.
- [CONVENTIONS.md](CONVENTIONS.md) — the rules code must follow.
- [ROADMAP.md](ROADMAP.md) — the order in which this gets built.
- [DEPENDENCIES.md](DEPENDENCIES.md) — every third-party crate, why it is there, and the
  `Cargo.lock` and MSRV decisions.
- [TOOLCHAIN.md](TOOLCHAIN.md) — how `lilytool` finds LilyPond and what it asks it.
- [CLI.md](CLI.md) — the command surface that makes ADR-0004 enforceable.
