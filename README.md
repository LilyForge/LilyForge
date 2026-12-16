<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/brand/mark-dark.svg">
    <img src="docs/brand/mark.svg" alt="" width="120">
  </picture>
</p>

# LilyForge

**LilyForge is an open-source ecosystem of libraries, services and applications for
[GNU LilyPond](https://lilypond.org/) — not merely an IDE.** Its purpose is to be the modern
infrastructure that LilyPond tooling is built on: a real parser for the LilyPond language, a real
build pipeline, a real model of graphical objects and geometry, and a real engine for explaining
why the engraver did what it did. A desktop IDE, a standalone language server and a headless CLI
are the first applications built on that infrastructure; they are not the whole of it.

The problem LilyForge exists to solve is that LilyPond's engraving process is opaque. Users can see
their input and their output, and must infer everything in between — so questions like *why is this
slur higher than I expected?* or *which of my six overrides actually set this value?* are today
answered by guess-and-recompile. LilyForge aims to make the engraving process observable,
explicable and controllable.

## Status

**Pre-release. There is no installable release yet.**

**What exists**: the whole ecosystem below, and a desktop IDE that is feature-complete for its first
release — the editor and language server, builds and the score preview, the grob tools and the
typographic debugger, authoring and proofreading tools (offline documentation, snippets, semantic
transformations, generated projects, and MIDI playback that plays articulation, ornaments and
fermatas as written), data recovery — qualified on macOS, Windows and Linux, with measured
performance and bounded in-process reliability.

Installers for the three platforms, a signed update channel and the release tooling exist too, and
have not yet been used for a published release.

**What is next**: a public beta and a release candidate, then 1.0. The packages are not signed with an
Apple or Microsoft certificate; [docs/INSTALLATION.md](docs/INSTALLATION.md) says what that means.

What exists today:

- a Cargo workspace that builds, tests, lints and documents cleanly on Linux, macOS and Windows,
  with the architectural rules enforced by CI;
- **`lilycore`**, the vocabulary every other crate is built on — diagnostics, spans, text, the
  virtual filesystem, layered configuration, tracing;
- **`lilytool`**, which finds the LilyPond on your machine, identifies it and probes what it can
  do, without a version-number lookup table anywhere;
- **`lilyfixtures`** and a corpus of 124 `.ly` fixtures whose declared behaviour has been checked
  against a real compiler;
- **`lilyproject`**, which opens a directory as a project: the manifest, the file index, the
  `\include` graph in LilyPond's own measured resolution order, entry-point inference, session
  state, proved-to-compile templates, and read-only VCS status;
- **`lilybuild`**, which compiles a score for real: an argument vector validated against the
  installed LilyPond's own capabilities, a managed process with streaming output and process-tree
  termination, diagnostics with correct positions and correct file identity, an artifact cache, a
  scheduler, watch mode, point and click, and a trust policy for untrusted scores;
- **`lilyforge`**, a headless command line with normalised exit codes and `--json` output on every
  command:

  ```console
  $ lilyforge build score.ly
  … starting
  … parsing
  … interpreting
  … drawing
  … finished
  succeeded

  Artifacts
    /…/out/score.svg (score)
  ```

- **`lilyparse`**, the LilyPond language front end: `docs/LILYPOND-GRAMMAR.md` (the complete
  grammar, verified against a real LilyPond invocation for every claim), a mode-stack lexer, a
  lossless concrete syntax tree, a recursive-descent parser that turns tokens into a real,
  grammar-shaped tree for every construct the grammar describes (with error recovery bounded and
  non-cascading by construction rather than an afterthought), incremental reparsing, a typed AST
  layer, an incremental query engine, the builtin database extracted from a real installation plus
  the semantic model built on it (symbol tables, a statically inferred context tree,
  `\override`/`\set`/`\tweak`/`\revert` tracked as a real per-property-path stack, exact-rational
  musical time, real language-aware pitch resolution), the cross-file definitions/references index,
  a real diagnostic catalogue (`docs/DIAGNOSTICS.md`, `LP0001…`) converting every one of those facts
  into an actual diagnostic, a canonical formatter (`docs/FORMATTING.md`) proven idempotent and
  meaning-preserving over the whole corpus, a `cargo-fuzz` target, and a measured
  differential-conformance report against a real LilyPond (`docs/CONFORMANCE.md`: 123 fixtures,
  90.2% agreement, every disagreement explained), exposed from the command line as
  `lilyforge fmt`/`check`.
- **`lilyls`**, the complete Language Server Protocol backend as a transport-agnostic library: LSP
  lifecycle and position-encoding negotiation, document sync, merged diagnostics, completion,
  hover, navigation, semantic tokens, formatting, code actions and refactoring, cross-file rename,
  folding and selection ranges, document links, inlay hints, signature help, and the namespaced
  `lilyforge/*` extensions;
- **`apps/lilyls-server`**, the real standalone stdio transport with a bounded worker pool,
  cancellation, real-binary smoke and conformance tests, and tested reference configurations for
  Neovim, Helix, Emacs and VS Code (the Kate configuration is documented but not GUI-verified);
- **`lilybridge`**, the typed Rust↔TypeScript boundary: versioned request/response/event envelopes,
  a uniform error model and cancellation, domain DTOs, generated JSON Schema and TypeScript with
  drift checks, stdio/WebSocket/optional Tauri transports, and a filtered, bounded event bus;
- **`packages/lilybridge-client`**, the generated TypeScript DTO package plus the
  transport-agnostic `BridgeClient`;
- **`groblens`**, the grob and geometry inspector: the Scheme probe (`GPL-3.0-or-later`, injected
  into instrumented builds, byte-identical to an uninstrumented build across the whole fixture
  corpus), a streaming versioned manifest reader, SVG parsing and indexing correlating rendered
  elements back to grobs, the coordinate-space engine (extents, skylines, a measured
  staff-space→point→SVG-unit chain), the grob model with genuinely independent X/Y reference-point
  parentage and broken-spanner-aware pieces, spatial and temporal query, a renderer-independent
  overlay model, and the bidirectional grob↔source map;
- **`grobtrace`**, the typographic debugger built on `groblens`'s model: property provenance
  joining runtime observation with `lilyparse`'s static semantic model, the Override Generator,
  skyline-based collision/contact/proximity detection, horizontal spacing and line/page-break
  analysis, Scheme evaluation in a dedicated trust-aware LilyPond process, an evidence-required
  explanation engine (`docs/EXPLANATIONS.md`), and geometric diff between two builds. Its own hard
  rule: the explanation engine states no cause that is not supported by collected data, and a
  causal claim cannot be constructed with empty evidence through its public API.

- **`apps/lilyforge`**, the desktop IDE (Tauri v2 + React + TypeScript + Monaco): a dockable shell
  with session-restored panel layout; a full editing workflow over `lilyls` (tabs, splits,
  external-change detection, encoding); a Build Manager, Output and Problems panels, a Command
  Palette and a schema-generated Settings UI; a multi-page score preview with bidirectional
  point-and-click; the Grob Inspector, Geometry Overlay, Property Viewer and Override Generator;
  and the typographic debugger — collisions, spacing/break analysis, a Scheme console, an
  evidence-bound explanation display, a Metadata Explorer, and workspace search/replace with
  atomic undo, in a full `it`/`en` locale. See `apps/lilyforge/README.md` for the complete account.

Every capability not listed above is stated as something LilyForge *will* do. There are no claims
about working software beyond the software that works.

## Components

Eleven Rust crates and three applications:

| Component | Kind | Responsibility |
|---|---|---|
| `lilycore` | crate | Shared foundations: errors, spans, diagnostics, text, VFS, config, tracing — **implemented** |
| `lilytool` | crate | LilyPond toolchain discovery, version and capability probing — **implemented** |
| `lilyfixtures` | crate | Shared test corpus and test harness — **implemented** |
| `lilyproject` | crate | Projects, workspaces, manifests, include graph, indexing — **implemented** |
| `lilybuild` | crate | Compilation, process management, cache, artifacts, point & click — **implemented** |
| `lilyplay` | crate | Bounded MIDI proofreading, native audio/MIDI output and evidence-based score following — **implemented** |
| `lilyparse` | crate | Lexer, incremental parser, lossless CST, AST, semantic model, diagnostics, formatter — **implemented in full**: grammar, lexer, lossless CST, parser, incremental reparsing, typed AST, query engine, builtin database, semantic model, cross-file index, diagnostic catalogue, canonical formatter, fuzzing, differential conformance |
| `lilyls` | crate | Complete transport-agnostic LSP backend — **implemented** |
| `lilybridge` | crate | Wire protocol, JSON Schema, DTOs, transports, event bus — **implemented** |
| `groblens` | crate | Graphical object inspector: probe, SVG analysis, geometry, overlays — **implemented** |
| `grobtrace` | crate | Debugger: property provenance, collision/spacing analysis, Scheme evaluation, explanation, diff — **implemented** |
| `apps/lilyforge` | app | Desktop IDE (Tauri v2 + React + TypeScript + Monaco) — **implemented** |
| `apps/lilyls-server` | app | Standalone stdio LSP binary for third-party editors — **implemented** |
| `apps/lilyforge-cli` | app | Headless CLI exercising every crate — **implemented**, and extended with every capability |

The dependency rules between them are defined in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and
are enforced in CI.

## What it does

Every capability below exists twice, deliberately: a headless engine — the actual observation,
analysis or generation logic — reachable through `lilyforge grob …` (`docs/CLI.md`), and an
interactive, visual surface in `apps/lilyforge`, the desktop IDE (click an object in a rendered
preview, drag to generate an override, and so on) — never a GUI feature with logic that lives only
in TypeScript ([ADR-0004](docs/adr/0004-logic-in-rust.md)).

- **Grob Inspector** — every fact about one grob: type, interfaces, dual X/Y reference-point
  parentage, extent, broken-spanner pieces, and its property snapshot classified against the
  installed LilyPond's own defaults (`groblens`, `lilyforge grob inspect|query`; IDE: the Grob
  Inspector panel, selection from a rendered preview click).
- **Geometry Inspector** — extents, reference points, skylines and parent relationships
  (`groblens::geometry`/`model`; IDE: the Geometry Overlay).
- **Property Provenance** — for any property of any grob, which default, `\override`, `\tweak`,
  `\set` or callback produced the final value, and where in the source it lives
  (`grobtrace::provenance`, `lilyforge grob why`; IDE: the Property Viewer's provenance chain).
- **Collision Debugger** — skyline-based (never bounding-box) collision, contact and proximity
  detection with typographic classification and severity (`grobtrace::collision`,
  `lilyforge grob collisions`), and an evidence-bound explanation engine on top of it
  (`grobtrace::explain`, `docs/EXPLANATIONS.md`, `lilyforge grob explain`; IDE: the Collisions and
  Explanation panels).
- **Scheme Debugger** — evaluate Scheme in a dedicated, trust-aware, timeout-bounded LilyPond
  process (`grobtrace::scheme`, `docs/SCHEME-DEBUGGER.md`, `lilyforge grob eval`; IDE: the Scheme
  Console, with a real, visible cancel action and callback breakpoints).
- **Override Generator** — turn a desired visual change into minimal, correctly scoped LilyPond,
  with verification via a temporary-overlay rebuild (`grobtrace::override_gen`,
  `lilyforge grob override`; IDE: the Override Generator, inserted through Monaco's own undo
  stack).
- **SVG Inspector** — correlate rendered SVG elements back to the grobs that produced them
  (`groblens::svg`; IDE: bidirectional point-and-click in the score preview).
- **Metadata Explorer** — the book/score/paper/layout/context structure of a compilation
  (`lilyforge project metadata`; IDE: the Metadata Explorer panel).
- **Interactive Layout Analysis** — horizontal spacing and line/page-break candidacy from real
  observed data, and geometric diff between two builds (`grobtrace::spacing`/`diff`,
  `lilyforge grob spacing|diff`; IDE: the Spacing panel, including a before/after comparison mode).
- **Workspace search and replace** — regex or literal search across a project's own indexed
  files, with an atomic, all-or-nothing multi-file replace and a single-action undo
  (`lilyforge search`; IDE: the Search panel).

See [docs/NON-GOALS.md](docs/NON-GOALS.md) for what LilyForge deliberately does *not* do.

## Building

**Only Rust is required to build the Cargo workspace.** The workspace builds from a clean checkout
with nothing else installed and reaches the crate registry and nothing else on the network.
`rust-toolchain.toml` pins the compiler, so `rustup` fetches the right one on the first build. Node
is required only for `lilybridge`'s generated TypeScript and schema-drift CI checks; it is not
invoked by `cargo build --workspace`.

| Component | Version | Needed for |
|---|---|---|
| Rust | 1.94.0 | Everything |
| `cargo-deny` | any recent | The `deny` stage of `cargo xtask ci` — `cargo install cargo-deny --locked` |
| `mdbook` | any recent | The manual — `cargo install mdbook --locked` |
| GNU LilyPond | 2.24 or later (2.26 recommended) | Toolchain discovery, compilation, and every test that needs a real LilyPond |
| Node.js | 25 or later | TypeScript generation and schema-drift checks; the desktop IDE |

LilyPond is **not bundled**. LilyForge discovers the installation already on your machine and works
with the version you have.

```bash
cargo build --workspace
```

```bash
cargo test --workspace --all-features
```

Reproduce the whole CI pipeline locally — format, lint, test, `--no-default-features`, docs, layer
check, `cargo deny`, and the manual — failing fast at the first stage that breaks:

```bash
cargo xtask ci
```

Build the API reference and the manual, and print where they landed:

```bash
cargo xtask docs
```

Check that no crate depends outside the set [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) §2.1
permits it:

```bash
cargo xtask check-layers
```

Every command above was executed successfully in this repository before being written here. On a
16-core M3 Max a clean debug build takes about 9 seconds and `cargo xtask ci` from an empty
`target/` about 18; the measured baselines are recorded in
[docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) §6.

## Documentation

| Document | What it is for |
|---|---|
| [docs/VISION.md](docs/VISION.md) | Why the project exists, its principles, success |
| [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) | Components, dependency rules, contracts |
| [docs/GLOSSARY.md](docs/GLOSSARY.md) | The vocabulary, verified against LilyPond itself |
| [docs/NON-GOALS.md](docs/NON-GOALS.md) | What LilyForge will not do, and why |
| [docs/adr/](docs/adr/README.md) | The architectural decisions, with alternatives and costs |
| [docs/CONVENTIONS.md](docs/CONVENTIONS.md) | Binding rules for code, docs, tests and commits |
| [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) | Every dependency, why it is there, and the build baselines |
| [docs/book/](docs/book/) | The manual — `cargo xtask docs` builds it |
| [docs/ROADMAP.md](docs/ROADMAP.md) | Where the project stands, and what remains before 1.0 |
| [docs/INSTALLATION.md](docs/INSTALLATION.md) | Installing a release and verifying a download |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute |
| [SECURITY.md](SECURITY.md) | Reporting a vulnerability |
| [docs/README.md](docs/README.md) | Index of the whole `docs/` tree |

Newcomers to LilyPond internals should read [docs/GLOSSARY.md](docs/GLOSSARY.md) first; it is
written to be read by engineers who have never seen a grob.

## Licence

The desktop application, the command-line tool and the language server are licensed
[`GPL-3.0-or-later`](LICENSE-GPL). The library crates are licensed under either of
[Apache License 2.0](LICENSE-APACHE) or [MIT](LICENSE-MIT) at your option, except for the code that
runs inside LilyPond, which is `GPL-3.0-or-later`. See [LICENSE](LICENSE) and
[docs/LICENSING.md](docs/LICENSING.md) for the details.

GNU LilyPond itself is a separate program, licensed `GPL-3.0-or-later` by its own authors, and is
not distributed with LilyForge.
