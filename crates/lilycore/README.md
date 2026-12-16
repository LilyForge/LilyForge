# `lilycore`

> **Foundations layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

Owns the vocabulary types every other crate needs, so that they are defined once: error conventions,
typed identifiers, source positions, the unified `Diagnostic` model, cooperative cancellation, text
handling, the virtual file system, layered typed configuration and `tracing` setup. It owns nothing
about LilyPond — if a type mentions music, it is in the wrong crate.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`.

## Modules

| Module | Owns | Depends on |
|---|---|---|
| `error` | `CoreError`, `Result`, and the message house style | nothing |
| `id` | `FileId`, `Symbol`, `Interner`, the `id!` macro | nothing |
| `span` | `TextSize`, `TextRange`, `Span` | `error`, `id` |
| `cancel` | `CancellationToken`, `Cancelled` | nothing |
| `text` | `Text`, `LineIndex`, `PositionEncoding`, `LineEnding`, `TextEdit`, `OffsetMap` | `error`, `span` |
| `diagnostic` | `Diagnostic`, `Severity`, `DiagnosticCode`, `SuggestedFix`, `dedup` | `error`, `id`, `span`, `text` |
| `vfs` | `VfsPath`, `Vfs`, `FileSystem`, `MemoryFileSystem`, `FileWatcher` | `error`, `id`, `text`, `cancel` |
| `config` | `ConfigLayer`, `Resolved<T>`, `ConfigHandle`, `CoreConfig`, `ConfigDirs` | everything below |
| `obs` | `init`, `ObsConfig`, `ObsGuard`, `redact_path` | `error`, `config`, `vfs` |

Three things are worth knowing before reading the API:

- **Every position conversion names its encoding.** There is no default. See
  [docs/POSITION-ENCODING.md](../../docs/POSITION-ENCODING.md), which every crate touching positions
  links to.
- **`Vfs` never writes to disk.** It reads through a `FileSystem` and holds unsaved buffers in memory
  as overlays. Saving is the caller's.
- **A `FileId` is scoped to the `Vfs` that issued it.** It is not a path, and it is not persistable.

## Feature matrix

| Feature | Default | Enables |
|---|---|---|
| `serde` | off | `serde` derives on the public data types — `Diagnostic`, `Span`, `TextEdit`, `VfsPath` and the rest |
| `async` | off | `CancellationToken::cancelled`, and the `tokio` driver behind `FileWatcher::into_async_receiver` |
| `watch` | off | the `notify`-based `FileWatcher` |
| `schema` | off | `config::json_schema_for`. Implies `serde` |
| `json` | off | `LogFormat::Json` in `obs::init` |

`--no-default-features` builds and provides **every** module. The features exist to keep `tokio` and
`notify` out of the dependency closure of a crate that uses neither — which is `lilyparse` — and
nothing about configuration or logging needs a runtime.

Two deliberate notes on the matrix. The `serde` **crate** is a mandatory dependency, because
`config` parses TOML with it, so the `serde` **feature** gates only the derives on the data types;
the configuration types derive `serde` unconditionally. And `json` puts the machine-readable
`tracing` layer behind a feature of its own.

## Measured performance baseline

**Measurements, not budgets.** The budgets CI enforces are the workspace's, in
`docs/PERFORMANCE.md`; these numbers are what a later measurement is compared against.

**Machine**: Apple M3 Max, 16 cores, 64 GB, macOS 14.8.7, `rustc 1.94.0`, the `bench` profile
(`inherits = "release"`, `debug = 1`). Wall clock, `criterion` 0.8, `--warm-up-time 1
--measurement-time 3`, the midpoint of the reported confidence interval.

**Corpus**: a synthetic 1 MiB LilyPond-like source, generated deterministically by `benches/core.rs`,
with roughly 5 % of its lines carrying non-ASCII characters in lyrics and markup. The generator is
committed; the file is not.

Reproduce with:

```bash
cargo bench --package lilycore --all-features --bench core -- --warm-up-time 1 --measurement-time 3
```

### Against the crate's targets

| Operation | Target | Measured | |
|---|---|---|---|
| `Text::from_str`, 1 MiB | < 10 ms | **260 µs** | 38× under |
| `LineIndex` construction, 1 MiB | < 5 ms | **1.11 ms** | 4.5× under |
| `offset_to_line_col`, any encoding | < 1 µs, O(log n) | **12.7 ns** ASCII line, **16.1 ns** otherwise | 60× under |
| `line_col_to_offset`, any encoding | < 1 µs, O(log n) | **2.2 ns** ASCII line, **4.3 ns** otherwise | 230× under |
| Single-character edit via `apply`, 1 MiB | < 100 µs | **817 ns** insert, **895 ns** replace | 110× under |
| `Vfs::contents` on an overlaid file, 1 MiB | < 1 µs | **11.7 ns** | 85× under |
| `CancellationToken::is_cancelled` | < 10 ns | **0.80 ns** | 12× under |

**Every target is met**, so nothing in this table is deferred.

The two conversion rows are given for both paths because the index has two: a line containing no
non-ASCII byte converts by subtraction, and a line containing some walks that line's non-ASCII
characters. Both are quoted, because quoting only the fast one would describe a corpus rather than a
crate.

### The O(log n) claim, measured

Locating the line containing an offset is a binary search over line starts, so the cost should grow
with the logarithm of the line count rather than with the byte count. Sixteen times the document for
four more comparisons is what that looks like:

| Document | `offset_to_line_col` at the last line |
|---|---|
| 1 MiB | 12.4 ns |
| 4 MiB | 14.3 ns |
| 16 MiB | 16.3 ns |

Two nanoseconds per quadrupling — two more comparisons — and nothing proportional to size.

### Other numbers worth recording

| Operation | Measured | Note |
|---|---|---|
| `Text::clone`, 1 MiB | **3.9 ns** | the snapshot-over-locks concurrency model depends on this |
| `Vfs::contents` from `MemoryFileSystem`, 1 MiB | **307 µs** | a full read and UTF-8 validation; deliberately not cached |
| `CancellationToken::check` | **0.81 ns** | the form hot loops use |
| Interning 512 already-known names | **3.16 µs** | 6.2 ns per lookup, `FxHashMap` |
| Interning 512 new names | **34.5 µs** | 67 ns per insertion, allocation included |

## Testing

195 unit tests, 19 property tests and 25 documentation tests. Everything runs in memory except the
tests that exist to exercise `OsFileSystem`, the `FileWatcher`, symlink resolution and atomic writes;
no test depends on the developer's home directory.

The property tests in `tests/properties.rs` check the position conversions **differentially** against
an independently written naive implementation, over generated Unicode that always includes
astral-plane characters — which are two UTF-16 code units and one UTF-32 unit, and therefore where
encoding bugs live.

```bash
cargo test --package lilycore --all-features
```

## API reference

The crate is not published yet — publication comes with the first public release. Build the
rustdoc locally:

```bash
cargo doc --package lilycore --all-features --no-deps --open
```
