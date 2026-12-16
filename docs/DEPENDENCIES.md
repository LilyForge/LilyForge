# Dependencies

> **Purpose**: record what every third-party crate in `[workspace.dependencies]` is for, what was
> considered instead where the choice was not obvious, and the rules for adding another.
> **Audience**: anyone about to add a dependency, and anyone reviewing that change.

Every entry here is a decision, not an inventory: a dependency that cannot be justified in a
sentence should not be in the graph.

---

## 1. The rules

1. **No crate names a version.** Versions are declared once, in `[workspace.dependencies]` in the
   root `Cargo.toml`. Every crate writes `dep.workspace = true`. This makes version drift between
   thirteen units impossible rather than merely discouraged.
2. **Every new dependency is justified in the change that introduces it**
   ([CONVENTIONS.md](CONVENTIONS.md) §1.5), and added to the table below in the same change.
3. **It must pass `cargo deny check`** — licence on the allow-list in [`deny.toml`](../deny.toml),
   no advisories, no duplicate versions, from crates.io.
4. **Prefer a crate already in the graph.** A second crate that does the same job as one already
   present is a duplicate maintenance surface, and `bans.multiple-versions = "deny"` will
   eventually force a choice anyway.
5. **No git dependencies.** `deny.toml` refuses them. A git dependency is unversioned,
   unauditable and cannot be yanked; if one ever becomes genuinely necessary it requires an ADR,
   and `sources.allow-git` is where that decision is recorded.
6. **No dependency is declared before something needs it**, with one deliberate exception noted in
   the table (`criterion`, declared with the workspace so that benchmarks never need to touch the
   root manifest).

---

## 2. What is declared, and why

Versions are the ones resolved on 2026-07-28; the manifest carries the compatible range, not the
exact version. `Cargo.lock` carries the exact one.

| Crate | Purpose | Used by | Notes |
|---|---|---|---|
| `thiserror` | Typed error enums in libraries | every library crate | [CONVENTIONS.md](CONVENTIONS.md) §1.2. Derive-only; no runtime cost. |
| `anyhow` | Error context in binaries | `xtask` and the applications | Permitted **only** in `apps/*` and `xtask`, never in a library's public API. Already used by `xtask`. |
| `tokio` | Async runtime for I/O-bound work | `lilycore`, `lilybuild`, `lilybridge`, the desktop app, the CLI | `default-features = false`. See §3.5. `apps/lilyforge-cli` enables `macros`, `rt-multi-thread`, `signal`, `process` and `time`; `lilybuild` enables `process`, `time`, `io-util`, `sync` and `rt` for its process manager. |
| `tracing` | Structured logging | every crate | The only logging facility ([CONVENTIONS.md](CONVENTIONS.md) §4). |
| `tracing-subscriber` | Subscriber, filtering, formatting | `lilycore`, the desktop app | |
| `tracing-appender` | Rotating log file, non-blocking writer | `lilycore`, the desktop app | |
| `serde` | Serialisation, with `derive` | nearly every crate | Needed by config, the manifest, the probe manifest and every DTO. |
| `serde_json` | JSON | most crates | LSP, generated schemas, `--json` CLI output. |
| `toml` | TOML | `lilycore`, `lilyproject`, `lilybridge`, `lilyfixtures`, the CLI, `xtask` | `lilyforge.toml`, and `layers.toml` in `xtask` today. |
| `ropey` | Rope for `lilycore::text` | `lilycore` | See §3.1. |
| `rustc-hash` | Fast non-cryptographic hasher | `lilycore`, `lilyparse`, `lilytool`, `lilybuild`, `lilyls` | See §3.6. |
| `percent-encoding` | `file://` URI escaping | `lilycore`, `lilybuild` | See §3.7. |
| `schemars` | JSON Schema generated from the Rust types | `lilycore`, `lilyproject`, `lilybridge` | See §3.8. Behind `lilycore`'s `schema` feature. |
| `camino` | UTF-8 paths | most crates | See §3.2. |
| `notify` | Filesystem watching | `lilycore` | See §3.3. |
| `notify-debouncer-full` | Debounce and coalesce watch events | `lilycore` | Same family as `notify`; the alternative is writing the debouncer ourselves. |
| `directories` | Platform config, cache and data directories | `lilycore` | Correct locations on three platforms without hard-coded paths. |
| `clap` | Command-line parsing, with `derive` | the CLI, `lilyls-server`, `xtask` | `xtask`, the CLI and `lilyls-server` each parse their own command line with it. |
| `cargo_metadata` | Reading the workspace graph | `xtask` | `xtask` only. See §3.4. |
| `insta` | Snapshot tests | `lilyfixtures`; tests | [CONVENTIONS.md](CONVENTIONS.md) §6. A **normal** dependency of `lilyfixtures`, which provides the snapshot helpers its consumers call, so the types are in its public API. |
| `proptest` | Property-based tests | tests | Required for the rope and incremental-parsing invariants. |
| `criterion` | Benchmarks | benchmarks | Declared with the workspace so that no benchmark would have to edit the root manifest. |
| `tempfile` | Temporary directories and same-directory atomic replacement | `lilycore`, `lilyfixtures`, `lilybridge`, `grobtrace`, the CLI, `xtask`; tests | A **normal** dependency of `lilyfixtures`, `grobtrace`, `apps/lilyforge-cli`, and `lilycore`: `lilycore` uses `NamedTempFile::persist` so replace-existing has the same atomic semantics on Windows and Unix. It remains a dev-dependency in most other crates. |
| `toml_edit` | Span-preserving, editable TOML document model | `lilyproject` | `lilyproject::manifest`. See §3.10. |
| `ignore` | `.gitignore`-aware directory walking | `lilyproject`, `xtask` | `lilyproject::scan`. See §3.11. |
| `gix` | Read-only git status | `lilyproject` | `lilyproject::vcs`. See §3.12. |
| `command-group` | Process-group and job-object process-tree termination | `lilybuild` | `lilybuild::process`. See §3.13. |
| `lsp-types` | Language Server Protocol 3.17 wire types | `lilyls`, `lilyls-server`, the desktop app | `lilyls`. Transport-free; no `tower-lsp`/`lsp-server` dependency. See §3.19. |
| `lsp-server` | Synchronous stdio JSON-RPC framing and connection lifecycle | `lilyls-server` | `apps/lilyls-server` only — never `lilyls`. See §3.20. |
| `crossbeam-channel` | MPMC channels for the worker pool | `lilyls-server` | `apps/lilyls-server` only. See §3.20. |
| `lilybridge` | The Rust↔TypeScript boundary crate itself | the desktop app, the CLI, `xtask` | Declared like every other ecosystem crate (path + version); consumed outside its own crate by `xtask gen-schema`, `apps/lilyforge-cli` and the desktop app. |
| `tokio-tungstenite` | Async WebSocket, on the existing `tokio` runtime | `lilybridge` | `lilybridge::transport::websocket`. See §3.21. |
| `futures-util` | `Stream`/`Sink` combinators (`.split()`/`.next()`/`.send()`) | `lilybridge` | `lilybridge::transport::websocket`, driving `tokio-tungstenite`'s `WebSocketStream`. See §3.21. `default-features = false`, `std` and `sink` only. |
| `tauri` | The Tauri v2 IPC/command/event types | `lilybridge` (optional), the desktop app | `lilybridge::transport::tauri`, behind the optional `tauri-ipc` feature — never in the default feature set. See §3.22. |
| `tauri-plugin-wdio-webdriver` | Embedded real-desktop WebDriver endpoint | the desktop app (`e2e` feature) | `apps/lilyforge/src-tauri`, optional `e2e` feature only. See §3.29. |
| `base64` | Base64 encoding for `build/fetch-artifact`'s protocol-generic fallback response | `lilybridge` | `lilybridge`, unconditional (every transport can answer this request). See §3.26 for why this is *not* what the real Tauri desktop preview page uses for its own hot-path artifact fetches. |
| `pulldown-cmark` | CommonMark rendering of LilyForge's own manual inside the IDE | `lilytool` | `lilytool`, behind the optional `manual` feature that `lilybridge` and `apps/lilyforge-cli` enable. `default-features = false`, `html` only. See §3.30. |
| `cpal` | The platform audio output behind playback's default backend | `lilyplay` | `lilyplay`, behind the non-default `native` feature. Held at 0.17.3: 0.18 requires `windows` 0.62, which would duplicate Tauri's 0.61. Links ALSA on Linux. See §3.31 and ADR-0012. |
| `midir` | Platform MIDI output ports, an additional playback backend | `lilyplay` | `lilyplay`, behind `native`. See §3.31. |
| `rustysynth` | Synthesis from a SoundFont 2 bank the user supplies | `lilyplay` | `lilyplay`, behind `soundfont` (implied by `native`). Pure Rust, no dependencies. No bank is bundled. See §3.31. |
| `allocation-counter` | Measuring that playback's real-time paths never allocate | `lilyplay`'s tests | Dev-dependency of `lilyplay`, linked into `tests/realtime.rs` alone, where it replaces the global allocator. See §3.31. |
| `read-fonts` | The `name`, `post`, `OS/2`, `cmap`, `hhea` and `GSUB` tables of installed fonts, for choosing the editor font | `lilycore` | `lilycore::fonts`, behind the optional `fonts` feature that `lilybridge` enables. `default-features = false`, `std` only. See §3.32. |

**The ecosystem's own crates are declared there too**, with a version as well as a path, and
consumers write `lilycore.workspace = true` exactly as they do for a third-party crate. Rule 1 is
the reason — the version lives in one place — and `deny.toml`'s `allow-wildcard-paths = false` is
the enforcement: a path dependency with no version is a wildcard, and an unbounded requirement is
what that setting refuses.

**Deliberately not declared** until something needs it: declaring a dependency before its consumer
exists produces unused-dependency drift and a manifest nobody trusts. `tauri` is the case worth
naming: `lilybridge` declares it only as the optional `tauri-ipc` feature's dependency — no default
feature of any library resolves it — and `apps/lilyforge`, the running Tauri *application*, is the
one crate that needs it unconditionally.

---

## 3. The choices that were not obvious

### 3.1 The rope — `ropey`

`lilycore::text` needs a rope with efficient line indexing, slicing and incremental edits
([ADR-0001](adr/0001-lossless-cst.md)).

**Chosen: `ropey` 1.6.** It is the mature option, it indexes by line as a first-class operation
rather than by scanning, and — decisively — it converts between char indices and **UTF-16 code
units** natively. That conversion is not a nicety: LSP and Monaco both address positions in UTF-16
code units while our internal offsets are UTF-8 byte offsets
([ARCHITECTURE.md](ARCHITECTURE.md) §6.2), and it happens on every keystroke.

**Considered:**

- **`crop`** — faster on some benchmarks and smaller, but has no UTF-16 conversion, which would
  put the hardest and most performance-sensitive part of the problem back on us.
- **`jumprope`** — optimised for concurrent editing workloads (CRDTs), which is not our shape; it
  also lacks the line-index API we would use most.
- **`xi-rope`** — the original, effectively unmaintained since the Xi editor stopped.
- **`String` with a line table** — viable for small files and hopeless for the 200-page score that
  [ARCHITECTURE.md](ARCHITECTURE.md) §9 makes the design target.

`ropey` 2.0 is in beta at the time of writing. We stay on the 1.6 line until it is released,
because an unreleased major version underneath the type every other crate passes around is not a
foundation.

**As consumed**: `ropey` backs `lilycore::text::Text` and is **not** re-exported. `Text` exposes
`chunks()` for scanning and `slice()` for extraction, so no crate above `lilycore` names a `ropey`
type and a future move to 2.0 is one crate's change rather than ten. Its UTF-16 conversions turned
out not to be the ones we use — the line index needs a *column* within a line, keyed by line, which
`ropey` does not offer — so the conversion is ours, over a per-line table of non-ASCII characters.
What `ropey` provides is the rope: cheap clones for snapshots, cheap edits, and chunk iteration that
never splits a `CRLF` pair.

### 3.2 UTF-8 paths — `camino`

Rust's `Path` is not UTF-8, so every path that reaches a diagnostic message, a URI, a JSON DTO or
a log line needs a lossy conversion at that point — dozens of them, each an opportunity to differ.
`camino`'s `Utf8Path` moves that conversion to the boundary where a path enters the program.

**Considered**: plain `PathBuf` with `to_string_lossy()` at each use — rejected because "lossy"
is a decision, and taking it in fifty places means taking it inconsistently.

### 3.3 File watching — `notify` and `notify-debouncer-full`

`notify` is the only cross-platform file watcher in the ecosystem with a maintained backend for
FSEvents, inotify and `ReadDirectoryChangesW`. There is no real alternative; the decision that
needed making was about debouncing.

Editors and build tools generate bursts of events for a single logical change — a save is often
several events, and a `git checkout` is thousands. `notify-debouncer-full` coalesces them and tracks
renames, which is exactly what `lilycore`'s VFS needs. Writing that ourselves is a well-known source
of subtle, platform-specific bugs.

Both are pre-1.0 and move together; they are pinned as a pair.

### 3.4 Reading the workspace graph — `cargo_metadata`

`cargo xtask check-layers` needs the real dependency graph. The alternative was to run
`cargo metadata --format-version 1` and deserialise it with `serde_json`, which we already have.

`cargo_metadata` was chosen because the format is Cargo's, not ours: hand-written structs for it
are a schema we would have to maintain against a tool that changes independently, and the failure
mode of getting it slightly wrong is a layer check that silently stops seeing some edges. It is
used by `xtask` only and is never in the dependency closure of a published crate.

### 3.5 The async runtime — `tokio`

`tokio` is fixed by [ARCHITECTURE.md](ARCHITECTURE.md) §8 and is not re-litigated here. What is a
decision is the feature set: it is declared with `default-features = false`, and each consumer
enables what it needs. **No crate enables `full`.** The `full` feature pulls in the whole runtime
including parts we have no use for, and once it is on nobody can tell which capabilities are
actually load-bearing.

The rule the runtime serves, also from §8: **async for I/O-bound work — process management, LSP
transport, file watching; a blocking pool or `rayon` for CPU-bound work — parsing, geometry,
indexing, hashing. CPU-bound work never runs on the async executor.** `lilycore` provides the
mechanism.

### 3.6 The interner's hasher — `rustc-hash`

`lilycore::id::Interner` is on the hottest path in the project: `lilyparse` interns every identifier,
grob name, property name and context name it meets, on every keystroke. `FxHash` is roughly an order
of magnitude faster than the default `SipHash` on short keys, and `rustc-hash` is a single file with
no dependencies of its own.

**Considered**: the default `std` hasher — rejected on measurement grounds, since interning is the
operation a profile of the workspace reaches first; `ahash` and `fxhash` — both fine, and both a
second crate doing the job `rustc-hash` does, which rule 4 above forbids.

**The trade-off, stated**: `FxHash` is not a keyed hash and is not resistant to deliberate collisions.
That is acceptable *here* because the keys are LilyPond identifiers from a file the user is editing:
a source file crafted to collide would slow its own author's editor down and nothing else. Where a
hash map is exposed to genuinely untrusted input elsewhere in the ecosystem, the default hasher is
used, and the choice is documented at that call site.

### 3.7 URI escaping — `percent-encoding`

`lilycore::vfs` converts between `VfsPath` and `file://` URIs in both directions, correctly, on three
platforms. Percent-encoding is small and completely specified, and it is also exactly the kind of
small completely specified thing that is subtly wrong when hand-written — a `%` without two hex
digits, a segment decoded before it is split, a non-ASCII byte encoded twice.

**Considered:**

- **`url`** — the obvious candidate, and rejected for a specific reason: its `Url::to_file_path` and
  `Url::from_file_path` are `cfg`-gated to the *host* platform. On Linux they refuse a Windows path.
  The Windows drive-letter and UNC round-trip has to be tested on all three platforms, so `url`
  would have made the requirement untestable on two of them. It also brings `idna` and its Unicode
  tables for a feature — internationalised host names — that a `file://` URI never uses.
- **Writing the codec ourselves** — rejected for the encoding half, where the table of which bytes are
  safe is the whole problem. The *grammar* half — the drive letter, the UNC authority, the `localhost`
  form — is ours, because it is where the platform-specific decisions are and where a general-purpose
  crate would not help.

### 3.8 JSON Schema — `schemars`

The settings schema is **generated from the typed structs**, so that the IDE's Settings dialog and
the TOML parser cannot drift apart; `lilybridge` needs the same machinery for the wire protocol's
data types. `schemars` is the maintained crate for this, it derives alongside `serde` rather than
duplicating its attributes, and it emits current-draft JSON Schema.

**Considered**: hand-written schemas — rejected, because a hand-written schema is a second definition
of every setting, and the failure mode is a Settings panel that offers a value the parser rejects;
`okapi` and `utoipa` — both oriented towards HTTP API description, which is not the shape of this
problem.

It is optional, behind `lilycore`'s `schema` feature, so that `lilyparse` does not carry it.

### 3.9 The duplications and the one licence exception in `deny.toml`

`lilycore` was the first crate to need entries in `deny.toml`'s relaxation slots; `lilyproject` adds
four more, all `skip` entries of the same shape. All are recorded there in full; summarised here so
that this document remains a complete picture of the graph:

| Entry | What | Why it cannot be resolved by us |
|---|---|---|
| `exceptions`: `option-ext` | `MPL-2.0`, reached through `directories` → `dirs-sys` | The MPL is file-level copyleft; we link it unmodified, which §3.3 of that licence permits. Named as one crate rather than admitting `MPL-2.0` generally |
| `skip`: `syn@2` | `syn` 2 and 3 both in the graph | Compile-time only, never linked into anything we ship. `serde_derive`, `schemars_derive` and `clap_derive` are on 3; `tokio-macros`, `tracing-attributes` and `zerocopy-derive` are on 2 |
| `skip`: `windows-sys@0.60` | `windows-sys` 0.60 and 0.61 | Platform bindings generated from the same headers. `notify` 8 is on 0.60; `clap` and `dirs-sys` are on 0.61 |
| `skip`: `toml_datetime@0.7`, `winnow@0.7` | `toml_edit`'s own versions of two small parsing crates, distinct from the ones `toml` 1.1 uses | §3.10. Neither type crosses into our own code |
| `skip`: `hashbrown@0.14`, `hashbrown@0.16` | Internal to `gix`'s own dependency graph (`dashmap`, `clru`, `gix-status`) | §3.12. A hash map implementation three layers below anything `lilyproject` calls |

None of the five puts two versions of a type into **our** code, which is the failure
`bans.multiple-versions` exists to prevent.

### 3.10 The editable manifest — `toml_edit`

`lilyproject::manifest` has two requirements plain `toml` cannot satisfy at once: every diagnostic a
malformed `lilyforge.toml` produces needs a real `Span`, and `Manifest::write` must round-trip a
manifest it did not create without destroying comments or key order.

**Chosen: `toml_edit` 0.23.** Parsing through `toml_edit::Document` (formerly `ImDocument`) records
a byte range for every key and value, which is exactly the position a `Diagnostic::builder` needs;
the same parse, converted with `.into_mut()`, is a `DocumentMut` that supports targeted mutation
and a `to_string()` that preserves everything the edit did not touch. One crate does both jobs; a
second crate for spans and a third for round-tripping would be two decisions where one already
exists.

**Considered:**

- **Plain `toml`, deserialising into `Manifest` directly** — the obvious first choice, and the one
  already declared for `lilycore::config`. Rejected for this crate specifically: it has no
  document-editing type, so `Manifest::write` would have to regenerate the file from the typed
  struct, discarding every comment and reordering every key on the first save. `toml::Spanned<T>`
  gives a span for one deserialised field at a time, not the "which unknown key, at which position"
  walk the manifest diagnostics need over an untyped document.
- **Writing a bespoke tolerant parser over `toml`'s AST** — rejected; `toml` does not expose one,
  and building a second TOML parser is exactly the kind of "subtly wrong when hand-written" case
  §3.7 already argues against for a different crate.

`toml` 1.1 remains declared and is unaffected: `lilycore::config` keeps using it, because
`lilyforge.toml` is explicitly a different file with different requirements (see
`lilycore::config`'s own module documentation) and nothing about layered application
configuration needs comment preservation.

`toml_edit` and `toml` are the same author's deliberately split pair and pull in their own,
independent versions of `winnow` and `toml_datetime`; §3.9's table gains two more narrow `skip`
entries for exactly that reason, on the same terms as the `syn`/`windows-sys` pair already there.

### 3.11 Workspace scanning — `ignore`

`lilyproject::scan` walks a project root respecting `.gitignore`, nested ignore files and
`files.exclude` from the manifest, in parallel, with a `CancellationToken` checked per directory.

**Chosen: `ignore` 0.4.** It is the crate `ripgrep` extracted for exactly this purpose: correct
`.gitignore` semantics (including `!`-negation, nested files and precedence), a parallel walker
builder, and symlink handling we can constrain rather than reimplement. Re-deriving gitignore glob
precedence by hand is a well-known source of subtle bugs — the same argument §3.7 makes for
`percent-encoding`'s table, applied to a grammar instead of an encoding.

**Considered**: hand-rolled `.gitignore` matching over `walkdir` — rejected; gitignore's negation
and directory-only patterns are easy to get subtly wrong, and `ignore` is already the dependency
`ripgrep`, `fd` and Cargo's own `cargo package` file-listing carry for the same reason.

### 3.12 Read-only VCS status — `gix`

`lilyproject::vcs` reports whether a project sits inside a git repository, its branch and HEAD, and
per-file status — strictly read-only, and it must degrade to `VcsStatus::Unavailable` rather than
fail when there is no repository or no `git` binary at all.

**Chosen: `gix` 0.87, `default-features = false`, `features = ["status", "sha1"]`.** It is a
pure-Rust implementation with no dependency on an installed `git` binary, which the
degrade-cleanly requirement effectively demands — shelling out to `git status --porcelain` would
make "is git installed" a second failure mode on top of "is this a repository", and would need
process-spawning machinery this crate has no other reason to carry. `default-features = false`
keeps out `gix`'s network transports (`http`, `ssh`), which read-only local status never uses;
`sha1` has to be requested back explicitly because it is part of `gix`'s own `default` set and
`gix-hash` refuses to compile with neither `sha1` nor `sha256` selected.

**Why 0.87 and not 0.86.** `gix` 0.86's `gix-protocol` 0.64 requires `bisync` `^0.3.0`, and
*every* 0.3.x of `bisync` is yanked — 0.3.0 and 0.3.1 both — so `yanked = "deny"` failed with no
semver-compatible way out: `cargo update -p bisync` has nothing to select. 0.87's `gix-protocol`
0.65 drops the dependency, and `bisync` leaves the lockfile entirely rather than being replaced.
`lilyproject` is the only consumer and its 118 tests pass unchanged across the bump; the
`status`/`sha1` feature selection and everything below is unaffected.

**Why 0.86 and not an older 0.7x release.** `gix` 0.75's dependency on `gix-date` `^0.11` carries
[RUSTSEC-2025-0140](https://rustsec.org/advisories/RUSTSEC-2025-0140), a `cargo deny check`
advisory failure; `gix-date` cannot be bumped past that constraint without bumping `gix` itself.
0.86 is the version whose `gix-date` requirement is already `>=0.12`, so the fix is a version
bump rather than a patched dependency. It also happens to remove `kstring` from the graph
entirely — 0.75 pulled it in (via `gix-config`) at a release requiring `rustc 1.96`, above this
workspace's `1.94` pin, which would otherwise have needed a `cargo update -p kstring --precise`
pin the same way `toml_edit`'s graph does not need one (§3.10 corrected accordingly: that MSRV
constraint turned out to belong to `gix`, not to `toml_edit`).

**Considered:**

- **Shelling out to the `git` CLI** — rejected: adds a runtime dependency on a binary that may not
  be installed, on top of the LilyPond one this ecosystem already manages, and turns status parsing
  into scraping porcelain output instead of reading typed values.
- **`git2` (`libgit2` bindings)** — rejected: links a C library, which conflicts with `#![forbid(unsafe_code)]`
  holding at the crate boundary in spirit even where the `unsafe` itself lives in the FFI shim, and
  adds a C toolchain to the build requirements this workspace otherwise avoids.

### 3.13 Process-tree termination — `command-group`

`lilybuild::process` kills a build's **whole** process tree on cancellation or timeout: a process
group signalled with `SIGTERM` then `SIGKILL` on Unix, a kill-on-close job object on Windows. Both
are platform calls behind `unsafe`, and introducing the workspace's first `unsafe` block needs an
ADR, which nothing justifies if a crate already encapsulates them safely.

**Chosen: `command-group` 5.0, `features = ["with-tokio"]`.** `AsyncCommandGroup::group_spawn`
extends `tokio::process::Command` to spawn into a process group (Unix) or a job object (Windows)
behind one safe API; `UnixChildExt::signal` (Unix only) sends a signal to the whole group via
`killpg`, which is what makes a graceful `SIGTERM`-then-`SIGKILL` possible rather than only a hard
`kill()`. On Windows, `kill()` alone is used — job objects have no graceful equivalent, and the
crate's kill-on-close guarantee is what protects against an orphan even if LilyForge itself is
killed first.

**Considered:**

- **Hand-written `setsid`/`killpg` and `CreateJobObject`** — rejected outright: this is exactly the
  `unsafe` block the non-functional requirement asks not to introduce without an ADR, for two
  platform calls a maintained crate already gets right, including the edge cases (reaping zombies
  in a loop, a job object's handle lifetime) a first attempt is likely to miss.
- **`std::process::Child::kill`** — insufficient by construction: it signals only the direct
  child, and LilyPond itself, or a wrapper script around it, can leave grandchildren behind.

### 3.14 The cache key's content hash — `blake3`

`lilybuild::cache::BuildCacheKey` hashes every file in a compilation unit's content. `rustc-hash`
(§3.6) is explicitly reserved for `lilycore`'s interner and the sparse tables in its line index — a
fast, **non**-collision-resistant hash, chosen there because an interner's own equality check
catches a collision before it matters. A cache key has no such backstop: two different files hashing
to the same key would silently serve one score's artifact for another's, which is a far worse
failure than a slow cache.

**Chosen: `blake3` 1.5.** A real cryptographic-strength hash, and the one the wider ecosystem
already uses for content addressing specifically — Cargo's own registry cache, Bazel's remote
cache, and Nix all use BLAKE3 for the same reason this cache needs it. Substantially faster than
SHA-256 at the sizes a LilyPond source file reaches, with no compromise on collision resistance for
this use.

**Considered:**

- **SHA-256** (`sha2`) — safe, well-understood, and slower for no benefit this cache needs;
  BLAKE3 was designed as its faster successor for exactly non-adversarial-but-still-collision-sensitive
  use like this one.
- **`rustc-hash` (FxHash)**, reused — rejected: explicitly a non-cryptographic hash by design
  (`docs/DEPENDENCIES.md` §3.6's own justification says so), and a cache key is precisely the
  place a fast, collision-prone hash cannot be trusted with correctness.

### 3.15 The watch stream — `tokio-stream`

`lilybuild::watch::watch` returns `impl Stream<Item = …>`, and `apps/lilyforge-cli`'s
`build --watch` consumes it. The `Stream` trait itself lives in `futures-core`; `tokio-stream` is
the official `tokio`-project crate that re-exports it and supplies `ReceiverStream` — wrapping a
`tokio::sync::mpsc::Receiver` as a `Stream` — and `StreamExt::next` for consuming one.

**Chosen: `tokio-stream` 0.1, default features off.** Minimal: this workspace needs exactly
`ReceiverStream` and `StreamExt::next`, both in the default build with no extra feature flags.

**Considered:**

- **The full `futures` crate** — rejected: an order of magnitude more surface (combinators, sinks,
  executors this workspace does not use) for the two items actually needed, and `docs/ARCHITECTURE.md`
  §8 already commits this workspace to `tokio` as its one async runtime; pulling in `futures`'s own
  executor-adjacent pieces alongside it is exactly the duplication `deny.toml`'s `multiple-crate-versions`
  policy exists to catch.
- **A hand-rolled `Stream` impl** via manual `poll_next` — rejected: `ReceiverStream` is exactly
  this, already written, already tested, by the crate that owns the channel type being wrapped.

### 3.16 Exact-rational musical time — `num-rational`

`lilyparse::music::Moment`/`Duration`/`Pitch` need exact rational arithmetic throughout —
`docs/GLOSSARY.md`'s own rule for [moment](GLOSSARY.md#moment): never floating point, so that
comparing two moments or adding two durations can never introduce the rounding error a score's
rhythm would visibly break on.

**Chosen: `num-rational` 0.4, with its `serde` feature.** The standard, widely-used Rust rational
type, with the exact operations this module needs (`Ratio::new`, arithmetic, `Ord`) already
correct and already tested by a much larger user base than this workspace could exercise alone.
`i64` numerator/denominator rather than a bignum backend: every rational this crate constructs
comes from a LilyPond duration log (`-10..=10` in practice), a dot count (a small `u8`), or a
multiplier fraction a user typed by hand — there is no operation here that grows a denominator
without bound. The `serde` feature is needed because a resolved `Pitch`'s alteration (a rational)
is embedded in `BuiltinDb` (§3.17).

**Considered:**

- **A hand-rolled `(i64, i64)` pair with manual `gcd`-reduction** — rejected for the reason §3.7
  and §3.11 both make about hand-written completely-specified things: reducing a fraction
  correctly (including the sign convention and the zero-denominator case) is exactly the kind of
  small, precise arithmetic that is subtly wrong on a first attempt, for a type this crate compares
  and adds throughout its hottest walk (assigning every event in a score a temporal position).
- **`fraction`** — a smaller, less-established alternative doing the same job; rejected under rule
  4, since `num-rational` is already the de facto standard and adding a second crate for identical
  functionality is exactly the duplicate maintenance surface that rule refuses.

### 3.17 The embedded `BuiltinDb`'s wire format — `postcard`

`xtask gen-builtins` serialises the builtin database it extracts from a real LilyPond installation;
`lilyparse::builtins::BuiltinDb` deserialises the `include_bytes!`- embedded result at first query.
Both sides need one format, and the generator's output must also be **byte-identical** across runs
against the same installation (an idempotent, diffable artefact a regeneration's diff can actually
be reviewed against).

**Chosen: `postcard` 1.1, with its `use-std` feature.** Designed specifically for this shape of
problem — a compact, `serde`-driven binary format meant to be embedded in a binary and read back
by the same schema that wrote it, with no self-describing overhead (`BuiltinDb`'s shapes are known
at compile time on both sides, so paying for field names or type tags at runtime would be pure
waste). Determinism here is a property of the *data* this workspace controls (every lookup table
in `BuiltinData` is a `BTreeMap`, serialised in sorted key order regardless of insertion order —
see `crates/lilyparse/src/builtins/schema.rs`'s own documentation) rather than of the format, but
`postcard`'s wire representation for a given value is itself fixed and unambiguous, which is the
property that matters once the data is deterministic.

**Considered:**

- **`bincode`** — the other obvious binary `serde` format, and the one this workspace might have
  reached for first. Rejected specifically because its major-version history has changed the wire
  format and the default integer encoding more than once, which is exactly the ambiguity an
  embedded-forever artefact cannot afford; `postcard` was designed after `bincode` explicitly to
  fix this class of problem for embedded and no-std targets, and this is precisely that use case
  even though `lilyparse` itself is not no-std.
- **`serde_json`** (already declared, §2) — rejected for this one purpose: JSON's self-describing
  overhead (field names, quoting, structural punctuation) multiplies the size of a database with
  hundreds of grobs and thousands of properties for no benefit nothing here reads by hand at
  runtime, and JSON's own number representation cannot round-trip an exact rational without extra
  encoding work `postcard` does not need.
- **Hand-rolled binary encoding** — rejected outright: this is exactly the "subtly wrong when
  hand-written" case §3.7 and §3.16 both already argue against, applied to an entire schema instead
  of one value type.

### 3.18 Edit-distance suggestions — `strsim`

`lilyparse`'s diagnostics offer "did you mean `NoteHead`?" against a large known-name set:
`BuiltinDb`'s grob/property/interface/context/markup-command/music-function tables, and the
cross-file `Index`'s own definitions.

**Chosen: `strsim` 0.11, its `levenshtein` function only.** A small, dependency-light crate whose
one job is string-similarity metrics; `docs/DIAGNOSTICS.md` states the bound this catalogue applies
(distance no more than half the candidate's length, capped at two suggestions) so a diagnostic never
offers ten equally-implausible misspellings.

**Considered:**

- **`lilyproject::manifest`'s own hand-rolled Levenshtein** (`closest_match`) — rejected as the
  source rather than adding a dependency, because `lilyparse` must not depend on `lilyproject`
  (`docs/ARCHITECTURE.md` §3.6, `layers.toml`'s rank ordering: `lilyproject` is `domain`-layer,
  `lilyparse` is also `domain`-layer, and layers.toml permits no same-rank edge not explicitly
  listed under `[[permitted]]`). The duplication this leaves between the two hand-rolled/
  crate-provided implementations is real; the fix is extracting a shared foundations-layer helper,
  not adding an inter-crate edge here.
- **Damerau-Levenshtein or Jaro-Winkler** (both also in `strsim`) — rejected: a misspelled grob or
  command name is overwhelmingly a single insertion/deletion/substitution away from the word the
  user meant, which plain Levenshtein already scores correctly; transposition-awareness
  (Damerau-Levenshtein) and Jaro-Winkler's prefix bias solve problems (`gerp`/`grep`
  swaps, matching short prefixes) this catalogue's actual failure mode — a dropped or added letter
  in a `CamelCase` grob name — does not exhibit often enough to justify the extra complexity.
- **A fuzzy-matching crate with its own index/search structure** (`fst`, `sublime_fuzzy`) —
  rejected as over-built: every candidate set here (`BuiltinDb`'s tables, one file's `Index`) is at
  most a few thousand names, checked once per diagnostic, not a hot path needing a trie or an
  n-gram index.

---

### 3.19 The LSP wire types — `lsp-types`

`lilyls` implements the Language Server Protocol as a transport-agnostic library:
`docs/ARCHITECTURE.md` §3.7 states plainly that it owns the protocol implementation but not the
transport, which is `apps/lilyls-server`'s job. That split needs a crate that supplies the wire
types — `InitializeParams`, `Diagnostic`, `CompletionItem`, `SemanticTokens`, and the rest of LSP
3.17's request/response/notification shapes — with no opinion at all about how a message reaches the
process: no stdio framing, no JSON-RPC dispatch loop, no async runtime tied to a transport.

**Chosen: `lsp-types` 0.97.** It is exactly that: a pure data-type crate (`serde`-derived structs
and enums matching the LSP specification) maintained alongside `rust-analyzer`, with no transport or
dispatch code at all. `lilyls`'s own methods (`initialize`, `did_change`, `completion`, …) take and
return `lsp_types::*` values directly, called by the crate's fake-client test harness with no
process or socket in the loop — proof that the crate really carries no transport assumption.

**Considered:**

- **`tower-lsp`** — rejected. It bundles the wire types with a `tower::Service`-based dispatch loop
  and a `tokio` transport built in; taking it would mean `lilyls` inherits a transport model before
  it has one, and `docs/ARCHITECTURE.md` §3.7's "does not own: transport" boundary would be fiction
  rather than fact. `apps/lilyls-server` is free to build its own dispatch loop, with or without
  `tower-lsp`, over the same `lsp_types` values this crate returns; that choice is deliberately not
  made here.
- **`lsp-server`** — rejected for the same reason as `tower-lsp` from the other direction: it is a
  synchronous stdio framing loop with no wire types of its own (it depends on `lsp-types` itself).
  It belongs in `apps/lilyls-server`, not in the transport-agnostic library.
- **A hand-rolled type set** — rejected: LSP 3.17 is a large, precisely specified protocol, and
  hand-transcribing its structures would be exactly the kind of duplicated, drifting definition
  `docs/DEPENDENCIES.md` rule 4 warns against, for no benefit — `lsp-types` is already the
  ecosystem's de facto standard for this, used by `rust-analyzer` itself, so its structures are
  battle-tested against real LSP clients rather than against this workspace's own tests alone.

**As consumed**: `lilyls`'s public API takes and returns `lsp_types` values directly for every
method in its surface, wrapping only where a stronger internal type is warranted (documented at each
such wrapper); no other crate in the workspace depends on `lsp-types` — it enters the graph at
exactly the layer `docs/ARCHITECTURE.md` §3.7 assigns it.

### 3.20 The synchronous stdio transport — `lsp-server` and `crossbeam-channel`

`lilyls` (§3.19) is transport-agnostic by design; something has to actually speak `Content-Length`-
framed JSON-RPC over stdio for a real editor to talk to, and that something is `apps/lilyls-server`.
It needs stdio framing, request/response/notification parsing, `$/cancelRequest` bookkeeping, and a
dispatch loop — and it needs a decision, upfront, about whether that loop is `async` or not.

**Chosen: `lsp-server` 0.10, `crossbeam-channel` 0.5, no async runtime.** `lsp-server` is a
synchronous, thread-and-channel stdio transport: a reader thread, a writer thread, and
`Connection::stdio()` handing the main thread a pair of plain `crossbeam_channel` channels to read
requests from and write responses to. `apps/lilyls-server` builds a small worker pool on top of it
(`dispatch.rs`, described in its own module doc) — a fixed number of threads pulling from one
unbounded `crossbeam_channel::Receiver<Task>`, each request answered by a `&self` query method on
`Arc<RwLock<LanguageServer>>`. This is deliberately **the same architecture `rust-analyzer` itself
uses** for the same reason: an LSP server's actual concurrency need is "run several independent
read-only queries at once, without blocking on the slowest one" — a problem a thread pool over
synchronous code solves completely, with no `async fn`, no executor, and no `Send`-across-await-
points constraint threaded through every query method's implementation.

**Considered:**

- **`tower-lsp` (or `tower-lsp-server`), on `tokio`** — rejected. It would pull `tokio` into an
  application whose actual I/O shape (blocking reads from stdin in one thread, blocking writes to
  stdout in another, CPU-bound parsing/analysis in the workers) has no async I/O in it at all —
  every "await point" would really be synchronous work wrapped in `spawn_blocking`, which is
  `async` syntax paying `async`'s complexity cost for none of its benefit. `tokio` already exists
  in this workspace (§3.5, `lilybuild`'s process manager, `apps/lilyforge-cli`), so the rejection
  here is not "we avoid async" as a blanket policy — it is that *this specific binary's* workload
  is a poor fit for it.
- **A hand-rolled stdio loop over `std::io` directly** — rejected: `lsp-server` is exactly this,
  already written, already used by `rust-analyzer` against the same protocol version this workspace
  targets, and already handles the parts that are easy to get subtly wrong (the writer thread not
  exiting until every sender clone is dropped, `Content-Length` parsing edge cases, `$/cancelRequest`
  racing a response). §3.19's "battle-tested rather than hand-transcribed" reasoning for `lsp-types`
  applies here too.
- **`std::sync::mpsc` instead of `crossbeam-channel`**: rejected narrowly — `lsp-server`'s own
  public API is expressed in terms of `crossbeam_channel::{Sender, Receiver}` (it is
  `lsp-server`'s direct dependency, not a free choice this crate makes independently), and the
  worker pool's own task queue reuses the same channel type rather than introducing a second one
  for no reason.

**As consumed**: confined entirely to `apps/lilyls-server` — `lilyls` itself depends on neither, and
`cargo xtask check-layers` treats an edge from `lilyls` to either crate as a violation, not merely
an oversight to flag. `apps/lilyls-server/tests/support/`'s own test client speaks raw
`Content-Length` framing directly (deliberately not `lsp-server`'s own client-side helpers, since
the point of those tests is exercising the real wire protocol an actual editor would produce, not
this crate's own framing code from the inside).

### 3.21 The WebSocket transport — `tokio-tungstenite` and `futures-util`

`lilybridge`'s WebSocket transport is one of ADR-0008 §10's named extension points — "alternative
frontends, over stdio or WebSocket" — and unlike the Tauri adapter it is **always compiled**, not
feature-gated, because it needs nothing beyond what `lilybridge` already depends on for its dispatch
loop.

**Chosen: `tokio-tungstenite` 0.28.** It wraps `tungstenite` (a mature, dependency-light WebSocket
protocol implementation with no opinion about the runtime) in `tokio`'s own I/O traits, so
`lilybridge::transport::websocket` reads and writes exactly the same `tokio` runtime — already a
mandatory dependency for stdio and the dispatch loop — rather than requiring a second async
runtime alongside it purely for this one transport. `futures-util` (`default-features = false`,
`std` and `sink` features only) is needed alongside it because `tokio-tungstenite`'s
`WebSocketStream` implements `Stream`/`Sink` but does not itself re-export the extension traits
(`.split()`, `.next()`, `.send()`) needed to drive them — the crate's own examples, and the wider
ecosystem, pull those from `futures-util`, and this workspace already carries several transitive
copies of it (through `tokio`, `gix`, `tauri`), so declaring it directly names an existing part of
the graph rather than adding a new one.

**Considered:**

- **A second, independent WebSocket crate** (`fastwebsockets`, `async-tungstenite`) — rejected:
  `tokio-tungstenite` already targets exactly this workspace's runtime, and introducing a second
  implementation of the same protocol for no functional gain is the duplication
  [DEPENDENCIES.md](DEPENDENCIES.md) §1(4) warns against.
- **Hand-rolling the WebSocket handshake and framing** — rejected on the same "battle-tested rather
  than hand-transcribed" grounds §3.19 and §3.20 already apply: the handshake, masking, and
  fragmented-message reassembly rules are easy to get subtly wrong, and `tungstenite` already
  handles them against the same protocol version every real browser and `wscat`-style tool speaks.

**As consumed**: `lilybridge::transport::websocket` only. No other crate needs either dependency.

### 3.22 The Tauri IPC transport — `tauri`

`lilybridge`'s third transport adapts Tauri's own command/event mechanism into the same
`dispatch::Dispatcher` stdio and WebSocket call, so `apps/lilyforge` never needs a protocol
divergence between "running inside Tauri" and "running as a standalone server."

**Chosen: `tauri` 2.x, `default-features = false`, behind lilybridge's own optional `tauri-ipc`
feature — never in the default feature set.** The **Rust** `tauri` crate is an ordinary crates.io
dependency that compiles without Node (Node is needed only to build the frontend assets a full Tauri
*application* embeds, which is `apps/lilyforge`'s concern, not this library's) — verified directly
rather than assumed.

**The real cost, recorded rather than hidden.** `cargo deny check`'s `[graph] all-features = true`
means this gate always evaluates `tauri-ipc`'s graph, even though nothing in the default feature set
resolves it. On Linux, `tauri`'s default windowing backend (`tauri-runtime-wry`) still links the
legacy, no-longer-maintained `gtk-rs` GTK3 bindings (seven separate `RUSTSEC` advisories) and,
through `tauri-utils`'s URL-pattern validation, five unmaintained `unic-*` Unicode crates: thirteen
advisories in total, none avoidable by any combination of Cargo features on `tauri` as published
today. `tauri-utils` also pulls `cssparser`/`cssparser-macros`/`dtoa-short`/`selectors`
(`dom_query`'s CSS engine), all `MPL-2.0` — the same file-level-copyleft case `option-ext` (§3.9)
already accepts, extended to four more crates. Every one of these is recorded, by name, with its own
justification, in [`deny.toml`](../deny.toml)'s `[advisories.ignore]` and `[licenses.exceptions]`.
This is a deliberate trade-off, not an oversight, and it is faced for real now that `apps/lilyforge`
makes this feature non-optional for its own build: it is revisited when a newer Tauri release has
migrated off GTK3.

**Considered:**

- **Adding `tauri` only with the desktop application** — rejected: the transport adapter existed
  before anything ran it, so that the grob and trace domains landed on a protocol already proven
  transport-independent for all three transports, not two.
- **A hand-rolled, minimal Tauri command shim avoiding the `tauri` crate's own dependency tree** —
  not viable: Tauri's command/event macros (`#[tauri::command]`, `AppHandle::emit`) are how a
  frontend actually receives IPC in a Tauri v2 application; reimplementing that surface would mean
  reverse-engineering Tauri's own private wire format rather than using its public API, which is
  both far more work and far more fragile than accepting a well-scoped, documented, optional
  dependency cost.

**As consumed**: `lilybridge::transport::tauri` only, behind `tauri-ipc`. A dependency-graph test
in `crates/lilybridge/tests/` and the workspace's `no-default-features`/`features` CI jobs both
confirm the default build resolves no `tauri` crate at all.

### 3.23 The first load-bearing Node dependency — `json-schema-to-typescript`

Every entry above this one is a Rust crate. `lilybridge`'s schema→TypeScript half needs a generator
that reads JSON Schema and emits `.ts`, and there is no Rust crate for that job worth preferring
over the tool the TypeScript ecosystem itself already uses — this is the one place in the dependency
policy where "prefer a crate already in the graph" (rule 1(4)) does not apply, because the graph in
question is `packages/lilybridge-client/package.json`, not `Cargo.toml`, and this is its first
entry.

**Chosen: `json-schema-to-typescript` (npm), invoked from
`packages/lilybridge-client/scripts/generate.mjs`, itself invoked by `cargo xtask gen-ts`.** It is
the de facto standard for exactly this conversion: draft 2019-09/2020-12 JSON Schema in, one
`interface`/type alias per schema out, `$defs`/`definitions` resolved into their own named types,
doc comments carried through from `description`. Nothing about `lilybridge`'s schemas is unusual
enough to need a bespoke generator, and `schemars`' own JSON Schema output (draft 2020-12) is
squarely within what this tool already targets.

**Node itself is load-bearing for CI — for CI alone.** `cargo build --workspace`,
`cargo test --workspace`, and every other Rust-only command never invoke `node` or `npm`; only
`cargo xtask gen-ts` and CI's schema-drift job do. Recorded precisely, so this is a decided fact
rather than a surprise the next contributor discovers by reading `.github/workflows/ci.yml` — see
that file's own `gen-ts` job comment.

**Generated output is committed**, alongside the JSON Schema it is generated from (§1's "committed
generated artefacts" carve-out, extended here exactly as `lilyparse`'s embedded builtin database
extended it first): `packages/lilybridge-client` is described as "published, versioned alongside the
protocol," and a consumer installing it from npm has no Rust toolchain to regenerate anything from —
the published package must contain real `.ts` files. CI's drift job regenerates both the schemas and
the TypeScript into a scratch location and diffs against what is committed.

**Considered:**

- **`quicktype`** — supports many more input/output language pairs than this workspace needs, at
  the cost of a much larger dependency surface and less direct control over per-property doc
  comments; rejected as more tool than the job (one schema shape, one output language) calls for.
- **A hand-written TypeScript mirror of each DTO** — exactly what ADR-0008 exists to prevent (type
  drift): out of the question by the same reasoning that ruled out every hand-written-types
  alternative in that ADR.
- **No intermediate schema, generating TypeScript directly from Rust** (`ts-rs` and similar) —
  ADR-0008 already rejects this at the protocol-design level: the JSON Schema is itself a
  deliverable, documenting the protocol for third-party clients and giving the historical
  compatibility suite something language-neutral to compare against.

**As consumed**: `packages/lilybridge-client` only — no Rust crate depends on it, and it lives
outside the Cargo workspace entirely, like `apps/lilyforge` (`docs/ARCHITECTURE.md` §3.11).

### 3.24 Read-only SVG parsing — `roxmltree`

`groblens::svg` needs to parse LilyPond's own SVG output and walk its element tree — never write
SVG, and never mutate what it reads.

**Chosen: `roxmltree`.** It parses into a borrowed, read-only tree over the source string rather
than an owning DOM, which is the right shape for "index a 100-page score's worth of SVG" (the
performance target: `SvgIndex::build`, 100-page score, under 200 ms) — no per-node heap allocation
for text content, no mutation API to accidentally reach for. A read-only, non-mutating parser is
sufficient and preferable, since `groblens` never writes SVG.

**Considered:**

- **`quick-xml`** — a streaming, event-based (SAX-style) reader. Faster for a single linear pass,
  but `groblens::svg::index::collect_elements` needs to walk parent-to-child composing transforms
  and correlate `xlink:href`/`data-grob-*` attributes across siblings — a tree, not a stream of
  events, is the natural shape for that, and reconstructing a tree from `quick-xml`'s events would
  duplicate what `roxmltree` already gives directly.
- **`xml-rs`** — an older, `Read`/`Write`-based streaming parser; slower than either of the above on
  published benchmarks and, like `quick-xml`, event-based rather than tree-based.
- **`sxd-document`/`minidom`** — mutable, owning DOM trees. Rejected for the same reason a mutable
  DOM was rejected in general: this crate never writes SVG, so an API built around building and
  mutating a tree is capability this crate has no use for and would rather not carry.

**As consumed**: `groblens` only, and only by `groblens::svg::index`; `groblens::svg::parse`'s
`Affine2` and transform-string parsing are hand-rolled (a three-function-call grammar,
`translate`/`scale`/`rotate`/`matrix`, not worth a dependency of its own — see
`docs/GROBLENS-PROBE.md` §6 for which forms real output actually uses).

### 3.25 The R-tree spatial index — `rstar`

`groblens::query` needs `hit_test` (nearest-first, radius-bounded) and `OverlayScene::culled`
(viewport intersection) over every grob's absolute bounding box, one index per page — the
performance targets (`SpatialIndex::build` under 10ms/page, `hit_test` under 1ms) rule out a linear
scan once a page holds more than a handful of grobs.

**Chosen: `rstar`.** A pure-Rust, `MIT OR Apache-2.0`-licensed R-tree (the georust organisation),
widely used, actively maintained, with exactly the two query shapes `groblens` needs already built
in: `nearest_neighbor_iter` (for `hit_test`'s nearest-first ordering) and
`locate_in_envelope_intersecting` (for `OverlayScene::culled`'s viewport test) over its own `AABB`
envelope type. No unsafe code in its public API surface beyond what a spatial index inherently needs
internally.

**Considered:**

- **A hand-rolled grid index** (bucket grobs by a fixed-size cell grid over the page) — simpler,
  but page dimensions and grob density vary widely across a real score (a dense chord cluster next
  to mostly-empty staff space), and a grid's worst case degrades to the same linear scan an R-tree
  is built to avoid; not worth reimplementing and re-verifying what `rstar` already provides.
- **`kiddo`** — a k-d tree, tuned for nearest-neighbour queries over *points*. `hit_test` and
  `culled` both query against grobs' *bounding boxes*, not points, which is what an R-tree is built
  around and a k-d tree is not.

**As consumed**: `groblens` only, by `groblens::query::spatial`. `groblens::overlay::OverlayScene`
shares the same per-page index for culling rather than building a second one.

### 3.26 Base64 for the fallback artifact-fetch path — `base64`

`build/fetch-artifact` has to work over **every** transport `lilybridge` speaks — Tauri IPC, stdio,
WebSocket — because a Rust-side test exercises the request directly, and the stdio/WebSocket
transports have no analogue of a custom URI-scheme protocol to serve raw bytes outside the JSON
envelope. Every one of those transports carries a plain JSON value, so the response needs a
JSON-safe encoding for the artifact's bytes.

**Chosen: `base64`.** The `rust-lang` project's own crate, the de facto standard choice, with the
exact API this needs — `Engine::encode`/`Engine::decode` against the `STANDARD` engine (RFC 4648,
padded) — and nothing else. `default-features = false` with only the `std` feature: `lilybridge`
does not build for `no_std`, does not need the crate's own optional `serde` support (this DTO
carries the encoded form as a plain `String` field, not a `Vec<u8>` with custom (de)serialisation),
and does not need the deprecated free-function API the crate keeps only for pre-`0.13` callers.

**Considered:**

- **Hand-rolling base64** — rejected on the same "battle-tested rather than hand-transcribed"
  grounds §3.19–§3.21 already apply: base64 has enough edge cases (padding, URL-safe vs. standard
  alphabets, streaming vs. one-shot) that re-deriving them for one DTO field is not worth it.
- **`data-encoding`** — a solid, more general alternative supporting several encodings at once.
  Rejected because `lilybridge` needs exactly one (standard base64) and `base64` is both more
  widely used in the ecosystem already present transitively (via `tauri`'s own dependency graph)
  and has the narrower, more obviously-correct API surface for a single fixed encoding.

**As consumed**: `lilybridge::handlers::handle_fetch_artifact` alone, for
`ArtifactBytesDto::bytes_base64`. **Not** used by `apps/lilyforge/src-tauri`'s own custom
`lilyforge-artifact://` protocol handler (`apps/lilyforge/src-tauri/src/main.rs`), which is the
actual path a running preview page takes to fetch an SVG's bytes: that handler reads the file and
serves the bytes directly as the HTTP response body, with no encoding step and no envelope at all —
the whole reason a custom protocol was worth building in the first place: the most efficient path is
not to round-trip the SVG through the JSON envelope as a base64 string. See
`apps/lilyforge/README.md`'s "Preview architecture" section and `docs/BRIDGE-PROTOCOL.md`'s
`FetchArtifact` entry for the full reasoning, and NFR §"`apps/lilyforge/src-tauri`'s domain
dependencies remain exactly `lilybridge` and `lilyls`" for why `base64` itself is a `lilybridge`
dependency only, never added to `apps/lilyforge/src-tauri/Cargo.toml`.

### 3.27 The native file/folder dialog — `tauri-plugin-dialog`

Opening and saving go through Tauri's native file dialogs (`Project: Open Folder`/`Open File`,
Export, Save As).

**Chosen: `tauri-plugin-dialog` 2.x.** The first-party Tauri plugin for exactly this: a native
OS folder/file picker, returning a path string. Matches every other "well-established library, not
hand-built" choice in this document (§3.1, §3.19–§3.21) for the same reason: a correct native file
dialog across macOS, Windows and Linux is a substantial platform-integration surface a first-party
plugin has already solved, not a good place for this workspace to reimplement.

**Considered:**

- **`rfd`** — a solid, non-Tauri-specific native-dialog crate (and, incidentally, one of
  `tauri-plugin-dialog`'s own transitive dependencies). Rejected in favour of the Tauri plugin
  specifically because it comes with the matching capability/ACL entry
  (`apps/lilyforge/src-tauri/capabilities/default.json`'s `dialog:allow-open`) that the shell's
  threat model requires every capability it exposes to have — using `rfd` directly would still need
  the same care taken to scope it, with none of the ACL integration.
- **A hand-rolled native dialog per platform** — not viable; this is exactly the kind of platform
  integration §3.1's "battle-tested rather than hand-transcribed" reasoning applies to.

**As consumed**: `apps/lilyforge/src-tauri/src/main.rs` (`.plugin(tauri_plugin_dialog::init())`)
and the frontend's own `@tauri-apps/plugin-dialog` (§7.1) for opening; the save dialog is opened
from Rust (`system.rs`), which records the answer as a permitted destination. The open picker itself touches no project
state; the path it returns crosses into `lilyproject`/the VFS only through `project/open`
(`crates/lilybridge/src/handlers.rs`), never directly.

### 3.28 Workspace regex search — `regex`

The feature is regex search across the open project's files. No crate already in the workspace graph
does general pattern matching over text — `strsim` (§3.18) is edit-distance, not pattern matching;
`lilyparse`'s own directive scanner is a hand-written recogniser for LilyPond's own fixed
`\include`/`\version` syntax, not a general-purpose engine a user's own arbitrary search pattern
could reuse.

**Chosen: `regex` 1.x**, the `rust-lang`-maintained crate every other evaluation in this document
defers to as "the standard choice" (see §3.7's own aside on why hand-rolling text processing is
avoided by default here). Guaranteed-linear-time matching (no catastrophic backtracking a user's
own malformed pattern could trigger — relevant for a live IDE feature, unlike a build-time codegen
tool that could tolerate worse), Unicode-aware by default (this workspace's own source files are
always UTF-8, `lilycore::text::Text`'s own invariant), and it is the same engine the Rust compiler
and `ripgrep` both build on, so it is exercised at a scale this workspace's own test suite cannot
approach.

**Considered:**

- **`fancy-regex`** — adds backreferences and lookaround at the cost of the linear-time guarantee
  (it falls back to backtracking for those constructs). Rejected: the feature is "regex search," not
  a specific advanced-syntax guarantee, and a pathological pattern typed into a live search box is
  exactly the case the plain `regex` crate's own core design principle exists to rule out.
- **Hand-rolled substring/glob matching only** — would satisfy a literal-string search but not
  "regex search"; rejected as not meeting the requirement, not as over-engineered.

**As consumed**: `crates/lilyls/src/search.rs` — `LanguageServer::workspace_search` compiles the
user's own query (escaped via `regex::escape` first when the caller did not ask for regex syntax)
into one `Regex`, matched per-line against each project file's own content, never against a
whole-file string a huge score would force into memory as one contiguous allocation.

### 3.29 Dedicated desktop automation — `tauri-plugin-wdio-webdriver`

The desktop qualification re-evaluated the historical direct-`tauri-driver` scaffold against Tauri's
current official WebDriver documentation (consulted 2026-08-21 for Tauri 2.11). Direct
`tauri-driver` still reaches Windows and Linux only; the recommended `@wdio/tauri-service` embedded
provider drives Windows, Linux and macOS through one scenario vocabulary.

**Chosen: `tauri-plugin-wdio-webdriver` 1.3.0**, paired with `@wdio/tauri-service` 1.3.0. The
plugin hosts the W3C endpoint inside the dedicated application under the additive Cargo feature
`e2e`. The default feature set does not compile or register it, making absence from normal and
production binaries a build-graph property rather than a runtime convention.

**The real cost, recorded rather than hidden.** As with `tauri-ipc` (§3.22), `cargo deny check`'s
`[graph] all-features = true` evaluates this plugin's graph even though no default feature
resolves it — and this plugin depends on the **modern** `glib` 0.21 family, while Tauri's own GTK3
windowing backend pins `glib` 0.18. Two generations of the same family in one graph is ten
duplicate crates: `glib`, `glib-macros`, `glib-sys`, `gio-sys` and `gobject-sys` themselves, the
build-time chain they pull behind them (`system-deps` → `cfg-expr` → `target-lexicon`), and the
manifest-reading pair `glib-macros` 0.21 needs (`proc-macro-crate` 3 → `toml_edit` 0.25, one
generation past the 0.23 this workspace pins in §3.10). Each is a `skip` entry in
[`deny.toml`](../deny.toml)'s `[bans]`, named individually with its own reason, and the 0.21
generation is the half skipped: 0.18 is what an ordinary `cargo build --workspace` on Linux
resolves, whereas 0.21 is reachable only with `e2e` on. None of these types crosses into
LilyForge's own code, which names none of them. Revisited when Tauri's stack leaves GTK3, which
would retire the 0.18 half and the duplication with it.

**Considered:** direct `tauri-driver` remains a documented Windows/Linux fallback but cannot qualify
WKWebView; the CrabNebula provider is cross-platform but requires a paid macOS API key; browser-mode
WebdriverIO does not exercise Tauri IPC, native dialogs or the custom artifact protocol and
therefore cannot qualify the desktop application.

### 3.30 Rendering LilyForge's own manual — `pulldown-cmark`

**Open LilyForge Manual**, and a separately labelled corpus of LilyForge's own documentation, both
work offline. The manual is the mdBook under `docs/book/src`, so the question is how its Markdown
becomes pages the IDE can frame.

**Chosen: `pulldown-cmark` 0.13**, with `default-features = false` and only `html` — the command
line's `getopts` is not wanted. It is the CommonMark parser `mdbook` itself is built on, so the
chapters render the way their authors already see them, and the heading anchors `lilytool` derives
from its events match the published book's exactly: compared page by page against `mdbook` 0.5.4's
output for all 42 chapters on 2026-09-12, with no difference. MIT, pure Rust, no `unsafe` in the
parts this uses, and it adds one crate beyond itself (`pulldown-cmark-escape`); `bitflags`,
`memchr` and `unicase` were already in the graph.

**Considered:**

- **Framing `mdbook build`'s output.** The pages exist already, but as a website: the sidebar,
  theme and search are scripts, and the documentation scheme serves every page under
  `default-src 'none'` so that nothing framed inside the IDE runs code. Relaxing that policy for one
  corpus relaxes it for both, and bundling a build directory would have made the application's
  packaging depend on `mdbook` being installed.
- **Rendering in the frontend.** Documentation indexing lives in Rust, and the CLI must search the
  same corpus; a second renderer in TypeScript would be a second notion of what a section is.
- **A hand-written Markdown subset.** The book uses tables, nested lists, fenced code and inline
  code throughout; a subset reader is a CommonMark implementation that has not yet met its bugs.

**As consumed**: `lilytool::docs::manual` only. The feature is off by default, so `lilyls` and
`lilyls-server` — which need toolchain discovery and nothing else from `lilytool` — carry neither
the parser nor the book's text.

**One consequence, recorded for the 1.0 release.** The chapters are embedded with
`include_str!` from `docs/book/src`, outside the crate's own directory. A workspace build and every
application binary are unaffected; `cargo package -p lilytool` would not find them. Should a
crates.io publication of `lilytool` ever be authorised, the manual has to be vendored into the
package or the feature left out of it.

### 3.31 MIDI proofreading playback — `cpal`, `midir`, `rustysynth`, `allocation-counter`

Playback's architecture was chosen from current primary sources and measured prototypes;
[ADR-0012](adr/0012-midi-proofreading-playback.md) records the decision and
[MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §8–§9 the measurements and licences. What this section adds is
the dependency reasoning.

**`cpal` 0.17.3 (Apache-2.0)** is the one output every supported platform has: an audio device, over
CoreAudio, WASAPI and ALSA. It is the most used audio I/O crate in the ecosystem (5.7 million
downloads in the ninety days to 2026-09-14) and is maintained by RustAudio. **Held one minor version
back on purpose**: `cpal` 0.18.2 requires `windows` ^0.62, Tauri 2.11 requires 0.61, and
`bans.multiple-versions = "deny"` refuses the eight duplicated `windows-*` crates that result. 0.17.3
accepts `windows` 0.59–0.62, resolves to Tauri's 0.61.3, and was checked for
`x86_64-pc-windows-msvc`. The pin lifts when Tauri moves to 0.62.

**`midir` 0.11.0 (MIT)** reaches CoreMIDI, WinMM and the ALSA sequencer with one API, and shares
`alsa` 0.11 with `cpal`, so Linux gains no second ALSA binding. It is an *additional* backend: on the
development Mac it enumerated zero ports, because no platform but Windows ships a MIDI synthesizer
endpoint.

**`rustysynth` 1.3.6 (MIT)** renders a SoundFont 2 bank in pure Rust with no dependencies of its own.
Measured allocation-free across 4,000 blocks with note and program churn, and 0.2 ms at p99 for a
512-frame block. It plays only a bank the user already has; nothing is bundled.

**`allocation-counter` 0.8.1 (MIT/Apache-2.0)** exists so the real-time claim is measured. It counts
per thread inside `measure`, has no dependencies, and replaces the global allocator only in the one
test binary that names it.

**Considered:**

- **`midly`** for reading MIDI files: `Unlicense`, which the licence allow-list does not admit, and
  unreleased since 2023-01-01. The reader LilyForge needs is small and has to enforce its own limits
  regardless; `lilyplay::smf` is fuzzed with arbitrary bytes.
- **`oxisynth` and `fluidlite`**: LGPL-2.1, outside the allow-list, and they still need a sound bank.
- **Web Audio or Web MIDI in the webview**: Web MIDI is absent from WebKit, so from two of the three
  webviews, and timing would sit beside rendering.
- **A hand-written test allocator**: needs `unsafe impl GlobalAlloc`, which `#![forbid(unsafe_code)]`
  refuses in every crate.

**As consumed**: `lilyplay` alone declares them. Its core builds with none of these; `soundfont` adds
`rustysynth`; `native` adds `cpal` and `midir`, and with them the build-time need for
`libasound2-dev` and `pkg-config` on Linux. `lilybridge` (and through it the desktop application)
and `apps/lilyforge-cli` enable `native`; `lilyls`, `lilyls-server` and every crate below the
boundary do not link an audio stack.

### 3.32 Listing the installed fonts — `read-fonts`

The Settings dialog lets a user pick the editor font from the fonts installed on their computer. The
webview cannot provide that list: WebKit implements no Local Font Access API, and measuring text in
the page can only confirm names someone already guessed. The list therefore comes from Rust.

**`read-fonts` 0.44 (MIT OR Apache-2.0)** parses OpenType tables. It is part of Google Fonts'
`fontations` project, which also backs Chrome's font stack, is actively released, and depends only
on `font-types` and `bytemuck` (already in the graph). `lilycore::fonts` finds the font files
itself — the system and user font folders of each platform, and the XDG data directories fontconfig
reads on Linux — then reads from each file only the table directory and the tables it needs, by
offset. Memory-mapping whole files would need `unsafe`, which `lilycore` forbids; reading a few
tables keeps a scan of the development Mac's 349 families under 100 ms.

**Considered:**

- **`fontdb` 0.24**, the obvious choice and the first one tried: it depends on `ttf-parser`, whose
  author declared it unmaintained (RUSTSEC-2026-0192, which `cargo deny` refuses), and `fontdb`
  itself comes from the same author. The advisory names `skrifa`/`read-fonts` as the alternative.
- **`font-kit`**: platform backends through Core Text, DirectWrite and fontconfig bindings, which would
  bring `core-text`, `dwrote` and a C `fontconfig` link, with their own duplicate-version risk against
  Tauri's `objc2` and `windows` crates.
- **Candidate names checked in the webview**: no dependency, but blind to any font not on the list.

**As consumed**: `lilycore` declares it behind `fonts`; only `lilybridge` enables that feature, so
the language server and the parser never link it.

---

### 3.33 AppKit termination — `objc2`, `objc2-app-kit`

The macOS desktop shell uses `objc2` 0.6.4 and `objc2-app-kit` 0.3.2, already in Tauri's dependency
closure, to route native application termination through the existing recovery barrier.
Only the AppKit `NSApplication` surface is enabled directly; no second windowing runtime is added.
Both dependencies are target-specific and absent from Windows/Linux dependency closures.

[ADR-0014](adr/0014-native-termination-barrier.md) records the confined unsafe-code exception and
its ABI, lifetime and instance-layout invariants. Replacing only the Quit menu would leave Dock
and Apple-event termination outside the barrier; replacing the whole delegate would discard
Tauri behavior. The module adds a same-size subclass with one compatible delegate method.

## 4. `Cargo.lock` is committed

This workspace produces applications — a desktop IDE, a language server binary and a CLI — and for
applications a reproducible build is worth more than downstream resolver flexibility. A CI failure
that appears because a transitive dependency published a patch release overnight is a failure with
no signal in it.

The cost is real and accepted: the crates this workspace publishes are
libraries, and a consumer of `lilyparse` resolves its own versions regardless — `Cargo.lock` in a
dependency is ignored. So the lock file buys reproducibility here and costs nothing there.

Updates are a deliberate, reviewable commit (`cargo update`), not a side effect of someone's
build.

---

## 5. MSRV policy

`[workspace.package].rust-version` is **1.94**, equal to the channel pinned in
[`rust-toolchain.toml`](../rust-toolchain.toml).

No margin is claimed, because no older toolchain has been built against this workspace, and
[CONVENTIONS.md](CONVENTIONS.md) §1.1 makes the MSRV a tested claim rather than an aspiration. An
untested MSRV is worse than none: it tells a downstream user something that has never been
verified.

The `msrv` job in [`ci.yml`](../.github/workflows/ci.yml) therefore verifies that the two values
still agree, so that raising the pin without deciding what to do about the MSRV fails in CI rather
than shipping. **Packaging decides** whether to support a real margin, at which point that job
becomes a build with the older toolchain.

---

## 6. Measured baselines

Measurements, not budgets. Performance budgets live in `docs/PERFORMANCE.md`; these numbers are what
a later measurement is compared against, to tell a regression from a workspace that was always this
size.

**Machine**: Apple M3 Max, 16 cores, 64 GB, macOS 14.8.7, `cargo 1.94.0`. Warm crate registry, no
network access needed.

| Measurement | Command | Result |
|---|---|---|
| Clean debug build | `cargo clean && cargo build --workspace` | **9.1 s** |
| Incremental no-op build | `cargo build --workspace` | **0.05 s** |
| Full local CI from a clean `target/` | `cargo clean && cargo xtask ci` | **18.3 s** |

The third figure is wall-clock for the whole invocation. `xtask` reports 8.6 s for its own stages;
the difference is Cargo building `xtask` itself before the first stage's timer starts.

These are the numbers for an **empty** workspace — thirteen units with no implementation. They are a
floor, and their value is as a floor: when a build that takes minutes is measured, this record says
how much of it is the workspace and how much is the code.

**With `lilycore` implemented**, on the same machine:

| Measurement | Command | Result |
|---|---|---|
| Clean debug build | `cargo clean && cargo build --workspace` | **12.2 s** |
| Test run, everything already built | `cargo test --workspace --all-features` | **5.7 s** |
| Test run from a clean `target/` | `cargo clean && cargo test --workspace --all-features` | **25.5 s** |
| Full local CI, warm `target/` | `cargo xtask ci` | **43.1 s** |

The gap between the second and third figures is compiling the test and benchmark targets, not running
them. Most of the fourth is the new `features` stage, which builds `lilycore` seven times over. Runtime
measurements for `lilycore` itself live in `crates/lilycore/README.md`, beside the machine
specification, because they are the crate's baseline rather than the workspace's.

---

## 7. Frontend dependencies (`apps/lilyforge`)

Everything above this section is a Rust crate, declared once in the root `Cargo.toml`. This section
extends the same discipline — what a dependency is for, why this one and not an alternative, what
uses it — to `apps/lilyforge/package.json`, so the frontend does not accumulate dependencies "by
convenience, one `npm install` at a time, with no single place recording why". Versions below are
the ones resolved on 2026-08-10; `package-lock.json` carries the exact ones.

**`packages/lilybridge-client`'s own devDependencies** (`typescript`, `json-schema-to-typescript`)
are not repeated here; that package has a real entry point (`main`/`types`/`exports` in its
`package.json`), since `apps/lilyforge` is its real consumer and importing raw, uncompiled
TypeScript source from a linked local package needs one.

### 7.1 Runtime dependencies

| Package | Purpose | Used by |
|---|---|---|
| `react`, `react-dom` | UI rendering | everything |
| `@tauri-apps/api` | `invoke()`/`listen()` — confined to `src/bridge/client.ts` alone | the bridge |
| `@tauri-apps/plugin-dialog` | The native Open Folder/Open File picker — confined to `src/bridge/dialog.ts` alone, mirroring `client.ts`'s own rule | opening |
| `@lilyforge/lilybridge-client` | The generated bridge client (`file:../../packages/lilybridge-client`) | the bridge |
| `zustand` | Typed stores | every store |
| `react-aria-components` | Accessible primitives, including the virtualized `Tree`/`Table` | the design system |
| `dockview-react` (+ `dockview` core) | The dockable panel shell | the shell |
| `i18next`, `react-i18next` | Runtime i18n | every string |
| `fuzzysort` | The Command Palette's fuzzy search | the Command Palette |
| `dompurify` | Replaces the older copy inside `monaco-editor`, through the alias in `vite.config.ts`; nothing else imports it. `MPL-2.0 OR Apache-2.0` | the editor's hover text |
| `lucide-react` | The one icon source: `NavRail`, `StatusChip`'s per-tone icons, and the seven glyph-replacement sites | the icon system |

**`zustand`** — chosen for the typed stores, over Redux Toolkit and Jotai/Recoil. No boilerplate (no
actions, reducers or a `Provider` wrapping the tree — every store is a plain hook), and its API
shape (`create<T>((set, get) => ({...}))`) makes "a store holds a DTO shape and a handful of
methods, no computed/derived selector that decides anything" the natural way to write one, which is
exactly the rule. Redux Toolkit's slice/reducer/selector machinery is more structure than a few
small stores need and invites exactly the kind of derived-selector logic the rule forbids;
Jotai/Recoil's atom-per-value model fits a UI with many small independent pieces of state better
than this app's shape (a handful of DTO-sized stores, each populated by one bridge call).

**`react-aria-components`** — chosen as a well-established headless/accessible-primitives library
over Radix UI and building on `react-aria`'s lower-level hooks directly. It is Adobe's own
production-tested accessible-component layer (the same primitives React Spectrum is built from), and
uniquely among the alternatives considered, it ships `Tree`, `Table` *and* a `Virtualizer` in the
same package — Radix UI has no tree or table primitive at all, which would have meant a second
library (or a hand-rolled one, rejected because correct keyboard navigation, focus management and
ARIA semantics for a menu or a dialog is a substantial, easy-to-get-wrong undertaking) for exactly
the two components accessibility cares most about. Every primitive in
`src/design-system/primitives/` is `react-aria-components` wrapped in this design system's own
tokens and class names — never restyled by forking its internals.

**`dockview-react`** — chosen for the dockable panel shell over `rc-dock` and `flexlayout-react`.
Actively maintained, TypeScript-native, with a serializable layout
(`DockviewApi.toJSON()`/`fromJSON()`) that maps directly onto layout persistence and session restore
with no adapter code of this app's own; `rc-dock` has had long maintenance gaps and
`flexlayout-react`'s layout model is JSON-serializable too but its React bindings are less actively
developed. `dockview`'s own theme is not used — `src/shell/panels/ PanelHost.css` maps its `--dv-*`
custom properties onto this design system's own tokens instead, so switching this app's theme also
re-themes the docking chrome with no dockview-specific code.

**`i18next` / `react-i18next`** — the de facto standard React i18n pairing, chosen over
`react-intl`/FormatJS for its separate, mature CLI extraction/lint tooling (`i18next-cli`, below)
matching the requirement for extraction tooling proven to find every user-facing string directly,
rather than needing a third package to add extraction to FormatJS's own runtime.

**`fuzzysort`** — chosen for the Command Palette's fuzzy search, as a well-established fuzzy-search
library, over `fuse.js` and a hand-rolled matcher. Zero dependencies of its own, a small,
synchronous `go(query, targets, {key})` API that needs no async indexing step for a registry this
small (a handful of commands today, never thousands), and noticeably faster on short, label-shaped
strings than `fuse.js`'s more general Levenshtein-based scoring — the exact workload (`"bld sta"` →
`"Build: Start"`) a command palette actually has. `fuse.js`'s configurable weighting and
nested-object search were considered and rejected as capability this flat `Command[]` list does not
need.

**`lucide-react`** — **one** lightweight, established, tree-shakeable, licence-compatible icon
source, used consistently — chosen over Heroicons and `@radix-ui/react-icons`. Tree-shakeable
per-icon named exports (`design-system/icons.ts` imports only the ~20 icons this app actually uses,
not the whole set), MIT-licensed, and an actively maintained fork of the original Feather icon set
with a materially larger catalogue — decisive for this app's specific need (an icon per
`WorkbenchGroup`/`WorkbenchPanelDescriptor` plus every `EvidencePresentation` tone, a broader
vocabulary than Heroicons' smaller set comfortably covers without mixing in a second source).
`@radix-ui/react-icons` was rejected for the same reason: a materially smaller, UI-chrome-focused
catalogue with no obvious icon for several of this app's own semantic tones (`inferred`,
`proposed`). `design-system/icons.ts` is the one module that imports from `lucide-react`; every
consumer (`NavRail`, `StatusChip`, the seven glyph-replacement sites) resolves a plain string id
through it, never importing an icon component directly.

**The Settings dialog's schema-driven fallback deliberately adds no dependency.** A
JSON-Schema-to-form library (`react-jsonschema-form`/RJSF, `@rjsf/core` and friends) was considered
and rejected: `lilycore::config::CoreConfig`'s schema is small and shallow (three top-level
settings, two of them C-like enums), and RJSF's own theming layer would need to be re-skinned
against this design system's tokens regardless — the same integration cost as a hand-rolled walker,
for a schema this small, with none of RJSF's overhead (a multi-package dependency tree, its own
validation engine, a bundle-size cost measured in hundreds of kilobytes) for capability (array
items, `$ref` cycles, custom widgets for exotic schema shapes) this application's one config type
does not exercise. `src/settings/jsonSchema.ts` is deliberately described as walking "the small
subset of JSON Schema `schemars` actually emits" rather than general JSON Schema, for exactly this
reason — see that module's own doc comment.

### 7.2 Development dependencies

| Package | Purpose | Used by |
|---|---|---|
| `vite`, `@vitejs/plugin-react` | Build tool and dev server | the build |
| `typescript`, `typescript-eslint` | The compiler and its ESLint integration | the build, linting |
| `eslint`, `@eslint/js`, `eslint-plugin-react-hooks`, `eslint-plugin-react-refresh`, `globals` | Linting, including the `docs/CONVENTIONS.md` §2 rules it mechanises | linting |
| `vitest`, `jsdom`, `@testing-library/react`, `@testing-library/jest-dom`, `@testing-library/user-event` | The test strategy | tests |
| `axe-core` | Automated ARIA/role accessibility checks | tests |
| `i18next-cli` | String extraction and hard-coded-string linting | i18n checks |
| `playwright` | The real-browser network/CSP audit; the browser engine `@playwright/test` below drives | the security audit |
| `@playwright/test` | The `test:visual` runner and `toHaveScreenshot()` snapshot matcher — not a second browser-automation framework, the test-runner half of the same `playwright` project, pinned to the identical version | visual regression |
| `@tauri-apps/cli` | `npm run tauri -- dev`/`build` | the desktop build |
| `@types/node`, `@types/react`, `@types/react-dom` | Type declarations | the build |

**`vite`** — fixed by ADR-0005 (the stack decision); not re-litigated here. Chosen over Webpack/
Rspack/Parcel for its de facto status as React's own recommended tool (the `create-vite` React+TS
template is what this scaffold's `tsconfig.app.json`/`tsconfig.node.json` project-reference split
follows) and, specifically for a Tauri app, first-class support in Tauri's own documentation and
`@tauri-apps/cli` scaffolding.

**`vitest`, `@testing-library/react`** — fixed by the project's frontend testing plan, which
names this pair explicitly; not re-litigated here either. `jsdom` is `vitest`'s own recommended DOM
environment for component tests; its absence of a real layout/rendering engine is exactly what
`src/design-system/primitives/Tree.test.tsx`/`Table.test.tsx`'s own module documentation records as
the reason the 50,000-row virtualization claim was verified manually in a real browser
instead of automated under it.

**`axe-core`** — chosen to verify accessibility automatically where tooling allows, over hand-rolled
ARIA assertions, because it is the industry-standard automated accessibility rule engine (the same
engine Lighthouse and most other browser a11y tooling is built on) and catches classes of ARIA
misuse (invalid role/element combinations, missing accessible names) a reviewer checking one
component's own test file at a time is likely to miss across the assembled whole —
`src/shell/Shell.axe.test.tsx` runs it against the full docked shell, not only individual
primitives. Its `color-contrast` rule is disabled there: jsdom has no layout engine to compute real
rendered colours against, and `src/design-system/tokens/contrast.test.ts` already checks contrast
with real colour maths against the declared token values directly, which is the more precise check
for this specific property.

**`i18next-cli`** — chosen over the older, now-deprecated `i18next-parser` (the tool most existing
i18next documentation still names). `i18next-parser`'s own npm listing carries a deprecation notice
recommending `i18next-cli`, its actively developed successor; `i18next-cli` additionally ships the
`lint` (hard-coded-string detection) and `types` (generated TypeScript definitions from the resource
files) commands the i18n checks need, in one tool rather than assembling extraction and linting from
two.

**`playwright`** — chosen for the network/CSP audit over Cypress and Puppeteer. Its
`page.on('request', ...)`/`page.on('console', ...)` APIs are exactly what
`scripts/security-audit.mjs` needs (every outbound request, and the browser's own
`Content-Security-Policy` violation log lines), and — decisively over Puppeteer, which offers the
same low-level API — it ships its own browser-binary installer (`npx playwright install chromium`)
with no separate Chromium-management step, and is already the tool the project's frontend testing
vision anticipates for browser-level checks of this kind. Cypress's test-runner-first design adds
structure (a full test-runner UI, its own assertion library) this one-off audit script does not
need; a plain Node script driving `playwright`'s browser-automation API directly is the smaller
dependency footprint for exactly two checks.

**`@playwright/test`** — not a second browser-automation framework: `playwright` above is the
browser-automation *library* `scripts/security-audit.mjs` drives directly with its own low-level
API; `@playwright/test` is that same project's structured test runner
(`test()`/`expect()`/`defineConfig`, the `toHaveScreenshot()` snapshot matcher), pinned to the
identical `1.62.1` version so the two never resolve a different bundled Chromium. Reusing it for the
visual-regression harness, rather than hand-building screenshot diffing on top of the bare
`playwright` API, is exactly what "the Playwright dependency already present" asks for — the missing
half of one already-chosen tool, not a new one.

---

## 8. Related documents

- [CONVENTIONS.md](CONVENTIONS.md) §1.5 — the dependency rules this document implements.
- [LICENSING.md](LICENSING.md) — what `deny.toml`'s licence allow-list enforces.
- [ARCHITECTURE.md](ARCHITECTURE.md) §8 — the concurrency doctrine `tokio` serves.
- [`deny.toml`](../deny.toml) — the mechanical form of §1(3) and §1(5).
- [`layers.toml`](../layers.toml) — the dependency rule *between our own crates*, which is a
  separate matter from this document.
- [POSITION-ENCODING.md](POSITION-ENCODING.md) — why the rope and the URI crate are the choices they
  are.
