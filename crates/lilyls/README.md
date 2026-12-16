# `lilyls`

> **Services layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

Owns the Language Server Protocol implementation as a **transport-agnostic library**: LSP
lifecycle and capability negotiation (including position encoding), document synchronisation onto
`lilycore::vfs::Vfs`'s overlay, wiring `lilyparse::db::AnalysisHost` to a real, resolved
`lilyproject::model::Workspace`, merging static and retained-build diagnostics with deduplication
and correct cross-`\include` attribution, context-aware completion, hover, navigation, semantic
tokens, formatting, code actions and refactoring, cross-file rename, folding/selection ranges,
document links, inlay hints, signature help, and the `lilyforge/*` custom-request namespace
(`docs/LSP-EXTENSIONS.md`). It does not own a transport — no stdio, no JSON-RPC framing, no
`lsp-server` dependency — that is `apps/lilyls-server`'s job (`docs/DEPENDENCIES.md` §3.20).

`lilyls` is the crate where the parse side (`lilyparse`) and the build side (`lilybuild`) meet, by
design (`docs/ARCHITECTURE.md` §3.7).

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1/§3.7 and enforced in CI by
`cargo xtask check-layers`. `lilyls` depends on `lilycore`, `lilyparse`, `lilybuild`, `lilyproject`,
`lsp-types`, `serde` and `serde_json` (the last two for the `lilyforge/*` extension DTOs' wire
serialisation — `lsp_types` covers everything standard-LSP shaped) — **no transport crate**: no
`lsp-server`, no `crossbeam-channel`, no async runtime. That is the one invariant this crate holds
exactly, and `cargo xtask check-layers` enforces it — `apps/lilyls-server` is where the transport
dependencies actually live (`docs/DEPENDENCIES.md` §3.20).

## Module map

```text
lilyls
├── server         LanguageServer, ServerCapabilities, lifecycle
├── negotiate      position encoding negotiation, URI/position boundary conversions
├── sync           document sync onto Vfs overlay, version tracking
├── analysis       AnalysisHost wiring: set_include_resolution from a real IncludeGraph, IndexDelta handling
├── diagnostics    merge (static + retained build), invalidation-on-change, per-file grouping
├── completion     context-aware completion driven by BuiltinDb + Index
├── hover          BuiltinDb descriptions + semantic-model facts
├── help           shared syntactic classification and local help targets
├── hover_docs     extracted Texinfo → portable Markdown
├── navigation     definition, references, document/workspace symbols (via ContextTree, Index)
├── semtok         semantic tokens, full and delta
├── cst            small CST-walking helpers shared by completion, hover and semtok
├── format         formatting, range formatting, on-type formatting
├── actions        code actions: quickfix, convert-ly, relative↔absolute, extract/inline, override-move
├── rename         prepareRename/rename with cross-file conflict detection
├── outline        folding ranges, selection ranges
├── links          document links, resolved through the real IncludeGraph
├── hints          inlay hints: elided duration, cumulative Moment, resolved relative pitch
├── siginfo        signature help
└── extensions     the lilyforge/* namespace: buildStatus, pointAndClick, grob/query
```

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilyls --no-deps --open
```

## The fake-client pattern

`lilyls` has no transport of its own, so its own tests play the client: they construct
`lsp_types` request values directly and call `LanguageServer`'s methods, asserting on the returned
values.

```rust
use lilycore::vfs::Vfs;
use lilyls::{LanguageServer, ServerConfig};

let (vfs, fs) = Vfs::in_memory();
fs.insert_str(
    lilycore::vfs::VfsPath::new("/score.ly").unwrap(),
    "\\version \"2.24.0\"\n{ c'4 d'4 e'4 f'4 }\n",
);
let mut server = LanguageServer::new(vfs, ServerConfig::default());
server.initialize(lilyls::test_support::fake_initialize_params()).unwrap();
```

See `crates/lilyls/tests/fake_client.rs` for the full suite, and `docs/book/src/` for the
developer-guide page walking through this pattern and how `AnalysisHost` is wired to a real
project.

## Contextual help coverage

Hover and F1 resolve source definitions through the compilation-unit index, then classify
builtins by their syntactic role. Music and markup commands have separate namespaces. Dotted
paths distinguish context types, grobs, context properties, grob properties and nested keys;
context fields and translator names are recognised in their configuration positions. Hover and
help actions share the classifier in `help`, including symbolic commands such as `\=`.

`tests/contextual_help.rs` derives its keyword inventory from parser dispatch and lexer tables,
independently of `EXTRA_COMMANDS`. All **61** recognised grammar commands have syntactically
parsed hover fixtures on each embedded release. The same suite checks every row of these
versioned tables, including the additional command descriptions:

| Source vocabulary | 2.24.4 | 2.26.0 | Help destination |
|---|---:|---:|---|
| Music functions and additional commands | 228 | 259 | Manual symbol |
| Predefined music events | 306 | 343 | Manual symbol, or event-name search for punctuation |
| Markup commands | 185 | 203 | Manual symbol |
| Grobs | 163 | 167 | Grob catalogue |
| Grob properties | 307 | 334 | Property catalogue |
| Context types | 41 | 43 | Context catalogue |
| Context properties | 227 | 236 | Manual name search |
| Translators (engravers and performers) | 160 | 163 | Manual name search |

These are **3,365 catalogue cases plus 122 grammar cases**, with assertions on the help-action
target and selected release. Negative cases cover catalogue names in markup prose, markup-only
commands used as music, the wrong property namespace, nested alist keys, source shadowing,
unsaved changes and block-local definitions across includes. A manual search offers ranked
results; it does not claim an exact manual page exists for the name.

The scope boundary remains the documented `lilyparse::index::Index` contract: cross-file
resolution is order-insensitive and does not reproduce the compiler's include-splice order.
Embedded Scheme is opaque, so Scheme bindings and interface symbols inside it do not receive
hover documentation. Interfaces remain available through the catalogue. Header and output
fields retain source-definition help rather than invented descriptions; closed value lists
(clefs, glyphs, instruments and similar completion vocabularies) are not descriptive hover tables.

Run the coverage and scope checks with:

```bash
cargo test -p lilyls --test contextual_help -- --nocapture
```

## Performance

Measured with `cargo bench -p lilyls --bench lilyls`, against the corpus's `large/long-file`
fixture (5,454 lines), on:

- **Machine**: Apple M3 Max, 64 GB RAM, macOS (Darwin 23.6.0), `aarch64-apple-darwin`
- **Rust**: 1.94.0, release profile

| Operation | Target | Measured |
|---|---|---|
| `did_change` → updated diagnostics available, largest `large/` fixture | < 100 ms | ~18 ms |
| `completion` response | < 50 ms | ~3.3 ms |
| `semantic_tokens_full`, largest `large/` fixture | < 100 ms | ~3.0 ms |
| `semantic_tokens_delta` after a small edit | < 10 ms | ~3.2 ms |

The completion situations added since that pass were measured on the same machine and fixture,
with the vocabulary as it now stands (`cargo bench -p lilyls --bench lilyls -- completion`):

| Case | What it answers | Measured |
|---|---|---|
| `completion/large` | the whole command list after a `\`, plus the document's own variables | 5.8 ms |
| `completion/with-block` | 236 context properties, ranked against the context's translators | 4.4 ms |
| `completion/music-glyph` | 664 glyph names — the largest table in the database | 4.4 ms |

`completion/large` is the same case the table above records at ~3.3 ms. The two numbers were not
measured in the same pass and the earlier binary was not re-run, so the difference is **not
attributed** here; what is measured is that both situations answering from the new tables are
faster than it, and that every situation tried before it is a string test over the current line.
All three are an order of magnitude inside the 50 ms budget.

One number in that table was measured twice on purpose. Loading the cross-file `Index`'s variable
names eagerly — which the command list needs and the others do not — cost `completion/with-block`
and `completion/music-glyph` 1.7 ms each (4.4 → 5.8 ms). Loading it on first use instead returns
them to 4.4 ms and leaves the cost with `completion/large`, which is the case that asks for it.

`did_change` → updated diagnostics on a small file and `hover` response were not separately
benchmarked (both are dominated by the same per-file query cost the table above already measures on
a much larger input); see `docs/PERFORMANCE.md` for the workspace's budgets.

### End-to-end, over the real transport

The table above measures `lilyls` in-process, with no transport. `apps/lilyls-server/tests/conformance.rs`
measures the whole stack instead: the real, release-built `lilyls-server` binary, driven over its
real stdio transport exactly as an editor would, running the scenario open → edit → diagnose →
complete → hover → navigate → format → rename → close 20 times per `large/` fixture, in one
long-lived process per fixture (a fresh process per iteration would measure process-startup cost,
not editing latency). p50/p90/p99 from a real run, same machine and Rust as above:

| Operation | `large/long-file` p50 / p90 / p99 | `large/multi-movement` | `large/dense-orchestral-page` |
|---|---|---|---|
| open → `publishDiagnostics` | 13.7 / 14.1 / 14.3 ms | 9.0 / 9.3 / 9.4 ms | 6.9 / 7.1 / 7.1 ms |
| edit → `publishDiagnostics` | 21.1 / 21.9 / 21.9 ms | 11.6 / 12.1 / 12.1 ms | 8.2 / 8.3 / 8.4 ms |
| `completion` | 8.5 / 8.8 / 9.1 ms | 5.9 / 6.0 / 6.1 ms | 5.2 / 5.4 / 5.5 ms |
| `hover` | 7.9 / 8.2 / 8.2 ms | 5.8 / 6.1 / 6.1 ms | 5.2 / 5.4 / 5.5 ms |
| `definition` (navigate) | 8.0 / 8.3 / 8.4 ms | 5.9 / 6.2 / 6.2 ms | 5.2 / 5.3 / 5.3 ms |
| `formatting` | 3.0 / 3.1 / 3.2 ms | 1.2 / 1.4 / 1.4 ms | 0.65 / 0.72 / 0.75 ms |
| `rename` | 8.0 / 8.4 / 8.4 ms | 5.9 / 6.2 / 6.3 ms | 5.2 / 5.3 / 5.4 ms |

`large/long-file` (5,454 lines, one long score) is consistently the slowest of the three despite
being smaller in byte count than `large/dense-orchestral-page` (sixteen simultaneous staves) —
consistent with per-file analysis cost tracking structural depth and statement count more than raw
size. Every sampled operation, on every fixture, completes comfortably under a "stays interactive"
bar; none approached the in-process budgets in the table above being exceeded end-to-end. Reproduce
with:

```bash
cargo test -p lilyls-server --release --test conformance -- --nocapture
```

## Testing

```bash
cargo test -p lilyls --all-features
```

Every test runs against `lilycore::vfs::MemoryFileSystem` except the `parts`-project-fixture tests
in `tests/fake_client.rs`, which materialise the fixture to a real temporary directory (needed
because `lilyproject`'s content scan reads through `lilycore::vfs::FileSystem`, and a project the
size of a real fixture tree is more naturally exercised against the OS filesystem than rebuilt by
hand in memory). One test — the diagnostic dedup-ordering proof — lives inside the crate
(`src/diagnostics.rs`'s own `#[cfg(test)]` module) rather than in `tests/`, because constructing a
realistic `lilybuild::BuildOutcome` needs a real, `Vfs`-issued `FileId`, which `lilyls`'s public API
deliberately gives no external caller a way to look up (`docs/ARCHITECTURE.md` AC-2: `FileId` is an
opaque handle scoped to the `Vfs` that minted it).
