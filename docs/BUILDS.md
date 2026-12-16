# Builds

> **Purpose**: what `lilybuild` builds, how it turns a request into an argument vector, what
> LilyPond's output actually looks like, and where the boundary with the scheduler sits.
> **Audience**: users whose build did something unexpected, and engineers working on `lilybuild`.

The component is [`crates/lilybuild`](../crates/lilybuild/); this document explains it, the code
defines it.

**`lilybuild` compiles one score, once, correctly** — that is its core. Caching, scheduling, watch
mode, the preview strategy, point and click and `convert-ly` are built on top of that core without
changing it; see §8.

---

## 1. Measured on the execution machine

Everything empirical in this document was measured on macOS 14.8/15, with **GNU LilyPond 2.24.4**
and **2.26.0**, both installed locally (Homebrew for 2.26.0; an unpacked official binary for
2.24.4). Re-verify on a different machine before trusting a claim here that matters to you, and
record any divergence.

### 1.1 Exit codes

| Code | Cause |
|---|---|
| `0` | Success — **including when warnings were emitted, and including when a `-d` option was rejected** |
| `1` | The compilation failed: a syntax error, a Scheme error, an unresolved `\include`, a missing input file |
| `2` | The command line was not accepted (`lilypond --nosuchflag`) |

**The exit code alone does not tell you whether the build was clean.** [`BuildStatus::derive`]
combines it with the parsed diagnostics: exit `0` with any diagnostic is `SucceededWithWarnings`,
never plain `Succeeded`. Exit `2` — LilyPond refusing LilyForge's own command line — should never
happen, since every option is validated before spawning; if it does, it is treated as a LilyForge
defect and a loud, synthetic `LB0001` diagnostic is added so the failure cannot be mistaken for a
problem with the score.

### 1.2 An unknown `-d` option is a warning, not an error

```console
$ lilypond -dnosuchoption=1 score.ly
warning: no such program option: nosuchoption
…
Success: compilation successfully completed        # exit 0
```

[`CommandLine::build`] validates every `-d` option against the toolchain's
[`Capabilities`](../crates/lilytool/src/capability.rs) before anything is spawned, refusing the
whole command line — with every problem reported at once — rather than let this reach LilyPond.

### 1.3 The phase vocabulary needs `--loglevel=INFO`

**This corrects an assumption the initial implementation made.** The phase lines progress reporting
depends on (`Parsing...`, `Interpreting music...`, `Preprocessing graphical objects...`,
`Finding the ideal number of pages...`, `Fitting music on N page(s)...`, `Drawing systems...`,
`` Converting to `…' ``) are **not printed at `--loglevel=PROGRESS` or `BASIC_PROGRESS`** — only
`` Processing `file' `` and the final `Success:`/`fatal error:` line are. They first appear at
`--loglevel=INFO`. `LogLevel`'s `#[default]` is therefore `Info`, not `Progress`, and every build
LilyForge runs sets `--loglevel` explicitly to one of `LogLevel`'s values (never left to LilyPond's
own default, which is `BASIC_PROGRESS`).

`INFO` also prints one additional, harmless line at start-up
(`` Changing working directory to: `…' ``) and, on a non-canonical working directory, a second
`` Processing `…' `` line; both are recognised as ordinary unrecognised text by the output parser
and never become diagnostics.

### 1.4 The anatomy of a diagnostic

The general form is `path:line:column: severity: message`, followed by the source line **split at
the error column** — the text before the column on one line, the remainder on the next:

```text
bad.ly:2:11: error: syntax error, unexpected end of input
{ c4 d e f
          
```

**Columns are 1-based counts of Unicode code points**, not bytes and not UTF-16 code units. See
[POSITION-ENCODING.md](POSITION-ENCODING.md) §6 and §6.5 for the conversion `crate::parse` performs.

Three complications, all handled by [`parse_output`]:

**A parenthesised continuation line.** An unresolved `\include` prints its whole search path on a
second line before the source echo:

```text
inc.ly:2:10: error: cannot find file: `nope.ily'
(search path: `/…/sub:/…:<datadir>/ly:<datadir>/ps:<datadir>/scm:…')
\include
         "nope.ily"
```

The search path is parsed into its component directories and appended to the diagnostic's own
message — see §6 for why it is not modelled as `lilycore`'s `RelatedSpan`.

**A Guile error prints its own trailer**, with no location of its own, after the source echo:

```text
scm.ly:3:2: error: Guile signaled an error for the expression beginning here
#
 (boom)
In procedure car: Wrong type argument in position 1 (expecting pair): ()
```

The trailer — which may run several lines, for a deep backtrace — is attached to the diagnostic
above it, the same way the search path is.

**A diagnostic with no location at all**, emitted before any file is opened:

```text
warning: no such program option: nosuchoption
fatal error: failed files: "bad.ly"
```

The first is a located-less diagnostic, attributed to the entry point with an empty span (there is
nowhere else to point it at). The second, `fatal error: failed files: …`, is **not** a diagnostic:
it is a summary naming the files that failed, and is reported as [`BuildMeta::failed_files`].

### 1.5 The backend and the formats must agree

Setting `-dbackend=svg` alone leaves `--formats` at its default and produces a spurious warning per
output:

```console
$ lilypond -dbackend=svg -dcrop -dpreview score.ly
warning: ignoring unsupported formats (pdf)
warning: ignoring unsupported formats (png pdf)
```

`BuildProfile::default_svg`/`print`/`preview` all derive their format from their backend
([`default_format_for_backend`]); a profile or a `--format` flag naming one explicitly is checked
against [`compatible_formats_for_backend`] rather than reconciled silently.

Naming the format is not enough for `-dcrop` and `-dpreview`: with `--formats=svg`, each still warns
`ignoring unsupported formats (png)`. This is why `BuildProfile::preview` sets neither.

### 1.6 Output file naming

With `-o out/score`:

| Option | File produced |
|---|---|
| — | `out/score.svg` (or `.pdf`, per format) |
| `-dcrop` | `out/score.cropped.svg` |
| `-dpreview` | `out/score.preview.svg` |
| `-dseparate-log-files` | `out/score.log` |

Multi-page output is named **one of two ways, and which one depends on the backend** — verified
directly against LilyPond 2.26.0 on one eight-page score:

| Backend | Multi-page file names | Base `out/score.{format}` also written? |
|---|---|---|
| raster (`--png`) | `out/score-page1.png`, `out/score-page2.png`, … | yes |
| SVG (`-dbackend=svg`) | `out/score-1.svg`, `out/score-2.svg`, … | **no** |

[`crate::artifact::predict`] computes the single-page candidates from the argument vector;
[`crate::artifact::confirm`] stats them and additionally globs for both per-page forms
([`crate::artifact::page_number`]), accepting only what exists **and** was written by this build — a
stale file from a previous build is otherwise indistinguishable from a fresh one. "Written by this
build" means new or changed since the output directory was listed just before the spawn, or modified
no earlier than that moment; the modification time alone is not trusted, because the wall clock can
step backwards during a build (observed in a virtual machine). Because the SVG backend writes no base artifact
at all once a score runs past one page, a format that produced pages never warns about its own missing
`Score` candidate.

### 1.7 Locale and paths

- **LilyForge compiles under a UTF-8 locale, never plain `C`.** Under `LC_ALL=C`, LilyPond cannot
  open an input file whose name contains a non-ASCII character
  ([TOOLCHAIN.md](TOOLCHAIN.md) §8.1). [`resolve_locale`] tries `C.UTF-8` first, then a short list
  of real locales, confirming availability against `locale -a` on Unix where possible; on a
  platform (or a machine) where none can be confirmed, `C.UTF-8` is used unconfirmed — several
  platforms, including this workspace's own macOS development machine, special-case it without
  listing it — and whether the choice was confirmed is recorded on `Invocation` for a support
  report to read.
- **An absolute input path is echoed back verbatim; symbolic links are not resolved.** So the same
  file can arrive spelled two ways within one build depending only on whether a link is involved.
  `lilybuild` resolves this by feeding LilyPond **already** symlink-resolved paths — see §6.

### 1.8 Localised output exists and must be detected

Under a non-English locale (a machine-wide setting LilyForge does not control, or a `LC_ALL`
override that failed to take effect), `lilypond --version` and the diagnostics are translated. If
none of `parse_output`'s recognised English markers appear in a non-empty log,
`BuildMeta::locale_understood` is `false` and a single `Warning` diagnostic is added — never a
silently "clean" result.

---

## 2. The build vocabulary

```text
BuildRequest  { unit, paths, profile, toolchain, output_dir, working_dir, include_paths, timeout }
      │
      ▼
BuildProfile  (validated)  ──▶  CommandLine  ──▶  child process
      │                                                │
      ▼                                                ▼
BuildPhase (progress)                        stdout/stderr lines
      │                                                │
      └──────────────▶  BuildOutcome  ◀────────────────┘
                          { status, diagnostics, files, artifacts, phases, invocation, log }
```

### 2.1 `BuildRequest::paths` — why a request carries paths

`lilyproject::include::CompilationUnit` carries `ProjectFileId`s, not paths: an id is scoped to one
`Project`'s `ProjectIndex`, and a `CompilationUnit` is meant to travel without one. `lilybuild`
depends on `lilyproject` but not on a live `Project`, so it cannot resolve an id back to a path by
itself. `BuildRequest::paths` is the resolved snapshot the caller builds once, from
`ProjectIndex::by_id`, before constructing the request; `apps/lilyforge-cli`'s `build` command is
the reference caller.

### 2.2 The shipped profiles

| Profile | Backend | Format | Notable options |
|---|---|---|---|
| `default` | `svg` | `svg` | `point-and-click` on |
| `print` | `ps` | `pdf` | `point-and-click` off |
| `preview` | `svg` | `svg` | `point-and-click` on, `preview`, `crop` |
| `check` | — (LilyPond's own default) | — | `print-pages` off |

A score that selects a backend itself (`#(ly:set-option 'backend 'cairo)`) overrides `-dbackend`,
and the SVG pages the Cairo backend writes carry no `textedit:` anchors, whatever
`-dpoint-and-click` says. So a profile asking for `svg` **with** `point-and-click` also loads
`lilyforge-keep-svg.ly`, written into the output directory, which selects `svg` again before each
book is written. LilyPond 2.24 honours only the last `-dinclude-settings`; before 2.26 a profile
that sets `include-settings` therefore gets one file that includes both. A score's own
`\pointAndClickOff` still applies.

`check` is the fastest way to answer "does this compile?": `-dno-print-pages` runs every phase up
to and including layout but skips the backend conversion entirely, producing **no artifact and no
`Converting to …` phase**, at exit `0` for a clean score (§1.3 measured this).

These four are the *built-in* profiles. The list a user chooses from is **the resolved project's**:
these four plus every `[build.profiles.<name>]` its manifest declares, computed by
`lilyproject::target::available_profiles` and preselected at `build.default-profile`. That the
frontend once carried a fixed four-element copy of this table, so a manifest's own `draft` profile
was unreachable from the IDE, is why the list is computed rather than copied.

### 2.2.1 Build targets

A **build target** is what a user asks for: a project, an entry point, a profile, and the output
role the manifest declares for that entry (`docs/PROJECTS.md` §2.3). `lilyproject::target` owns the
model.

`BuildTargetId` composes identities that already exist — the project root, the entry point's
project-relative path, the profile name — rather than minting an opaque one. Three consequences,
all of them the point: it survives a restart, it survives a rescan or a file-tree reordering
(because it names a path rather than a `ProjectFileId`, which is an interning-order artefact), and
it round-trips through text as `<entry>::<profile>` — so the same string is a session key, a
per-target preview slot, a bridge parameter and `lilyforge build --target`'s argument.

**`lilybuild::scheduler::BuildTarget` is a different, narrower thing with a similar name**: the
coarsest identity two *scheduler requests* can share, keyed by `ProjectFileId` because it never
outlives one process. The two agree on (project, entry, profile) by construction; the first is the
user-facing, persistable one.

A target that cannot be built is reported with the reason — a profile that does not exist, an entry
point that is gone, an `\include` that does not resolve — rather than omitted. An omitted target
looks like a bug in the project, and a user cannot act on it.

### 2.3 `BuildOutcome::files` — the other addition

A `Diagnostic`'s `FileId` is only meaningful within the `Vfs` that issued it (`lilycore::id`'s own
documented invariant), and that `Vfs` is internal to one call to `Builder::run`. Without a
resolution table, a caller could not turn a diagnostic back into a path at all.
`BuildOutcome::files: BTreeMap<FileId, VfsPath>` is that table — every file in the compilation unit,
plus any external file a diagnostic happened to name — and is deliberately **not** part of the
outcome's own `--json` shape (a raw `FileId` is an internal index, not a contract);
`apps/lilyforge-cli` resolves through it to build its own path-and-position response.

### 2.4 Which LilyPond a build used

`BuildHistoryEntryDto.toolchain` records the installation a build actually ran, and two facts about
*how it was chosen*: whether it came from automatic discovery rather than a binding anybody
expressed (`is-fallback`), and whether some layer named a path that was not there
(`had-unresolved-binding`). See [TOOLCHAIN.md](TOOLCHAIN.md) §7.2 for the precedence itself.

The second field is the one worth understanding. It is `true` **even when a lower layer then
supplied a usable installation**, because that is precisely the state a user has to be told about:
their pinned installation moved, builds carried on, and the output came from a different LilyPond.
Recording it on the build makes that answerable after the fact rather than only before it.

---

## 3. The process manager

`lilytool::exec` is a probe helper: output buffered whole, only the direct child killed, invocations
expected to finish in well under a second. `crate::process::Builder` is the opposite on every one of
those properties — streaming, tree-killing, potentially long-running — and the two must not merge.

- **Concurrent stdout/stderr readers**, each a detached `tokio` task feeding a bounded
  `mpsc` channel; a single point assigns the monotonic sequence number lines are ordered by,
  which is what makes `-djob-count`'s interleaving representable at all.
- **Process-tree termination** via [`command-group`](https://docs.rs/command-group): a process
  group and `SIGTERM` → five-second grace → `SIGKILL` on Unix; a kill-on-close job object on
  Windows, where `kill()` is the only operation and is used directly. This is what keeps
  `#![forbid(unsafe_code)]`: the crate's own two platform calls are encapsulated by a dependency
  rather than hand-written.
- **Termination happens before the readers are joined**, not after: a still-running child holds
  its pipes open, and awaiting a reader on a pipe nobody has closed is a hang, not a bug that shows
  up in a stack trace. `docs/BUILDS.md` records this because it is the one ordering mistake in this
  area that every naïve implementation makes once.
- **Cancellation and the timeout are both checked in the same `tokio::select!`** as the next log
  line, so either takes effect as soon as the current line has been processed, not only between
  polls of the child.

---

## 4. Environment

`lilybuild` constructs the child's environment; it does not inherit the parent's wholesale (a full
`env_clear` risks breaking Windows CRT/DLL lookups that depend on variables neither this crate nor
LilyPond has any business naming). Concretely:

- `LC_ALL`/`LANG` set to the resolved locale (§1.7); `LANGUAGE` emptied, because GNU `gettext`
  consults it ahead of `LC_ALL`.
- Every variable **LilyForge itself reads** — anything prefixed `LILYFORGE_` — is removed from
  what the child inherits.
- `LILYPOND_DATADIR` is never set: the `Toolchain` that identified this LilyPond already knows its
  own data tree, and setting the variable would let a stray one in LilyForge's own environment
  silently redirect the build.

---

## 5. The golden log corpus

`crates/lilybuild/tests/logs/` holds captured (never hand-written) LilyPond output, with a
provenance sidecar per log recording the version, the platform, the exact command and the date.
`cargo xtask capture-logs` regenerates it against the LilyPond currently installed, and refuses to
overwrite a log whose provenance names a different version than the one it finds. The directory names
in the committed logs have been shortened; nothing else in them was changed.

At the time of writing, both **2.24.4** and **2.26.0** were available on the machine that captured
this corpus (2.24.4 from an unpacked official binary, not a package manager, since Homebrew on this
platform carries only the current release). Where only one version could capture a particular
shape, that is recorded in the shape's own provenance rather than silently generalised from the
other.

---

## 6. Position conversion

Reference: [POSITION-ENCODING.md](POSITION-ENCODING.md) §6 and its new §6.5. In one sentence: a
1-based LilyPond column is a **code-point** count, converted to a `TextSize` byte offset via
`lilycore::text::LineIndex::line_col_to_offset` with `PositionEncoding::Utf32`, adjusted by `-1`
code point on the file's first line when it carries a byte-order mark, and clamped to the line's end
(logged at `debug`) when the column is past it.

File identity — matching a path LilyPond names against the compilation unit — relies on both sides
already being canonical, rather than resolving symlinks at parse time: `Builder::run` resolves the
entry point and every included file through `lilycore::vfs::resolve_symlinks` **before** spawning
LilyPond, and hands it the resolved paths. Because LilyPond is measured to echo an absolute input
path verbatim, what comes back is therefore already in the same, canonical form — matched by plain
lexical `VfsPath` equality, no second resolution needed, and no filesystem access inside the
otherwise-pure `parse_output`.

---

## 7. Diagnostic provenance

Every LilyPond diagnostic carries the single code `LB0000` — "uncatalogued". `lilybuild` keeps no
catalogue of LilyPond's own messages (the `LP` catalogue in `docs/DIAGNOSTICS.md` is `lilyparse`'s);
it raises LilyPond's own message with no LilyForge code attached beyond that placeholder, so that
any later cataloguing is additive rather than a rewrite.

---

## 8. The cache, the scheduler, watch mode and the preview strategy

These live beside the core in the same crate (`crate::cache`, `crate::scheduler`, `crate::watch`,
`crate::preview`, `crate::pointclick`, `crate::trust`, `crate::version`); this section is the
vocabulary and the measured numbers, `docs/SECURITY-BUILD.md` is the trust and resource-limit
narrative in full, and `crates/lilybuild/src/lib.rs`'s rustdoc is the module map.

### 8.1 The cache key

```text
BuildCacheKey = blake3(
    for each file in the compilation unit, sorted by ProjectFileId:
        its resolved path, then a content hash of its current bytes,
    the toolchain's BinaryFingerprint (path, size, mtime — not just its version string),
    the toolchain's version string,
    CommandLine::fingerprint()  (itself BuildRequest::content_hash: entry, every file's id and
                                  path, the profile, the toolchain, the working and output
                                  directories, the include paths),
)
```

What it **does** account for: every byte of every file in the compilation unit, which toolchain
binary will run (not merely which version string it claims), and everything about the profile and
command line that determines the argument vector. What it does **not** account for, and must not
be relied on to: anything about the machine's environment beyond that — `LC_ALL` is fixed by
`crate::cmdline` regardless, so it is not part of the key; the wall-clock time is never part of the
key, by construction, which is what makes the key reproducible across machines and across runs.

Rendered as 64 lowercase hex digits (a BLAKE3 digest), which is also the artifact store's entry
directory name — see `docs/DEPENDENCIES.md` for why BLAKE3 rather than `rustc-hash` (the latter is
explicitly reserved for `lilycore`'s interner, not for a cache key that must be collision-resistant
across arbitrary file content).

### 8.2 The store

Content-addressed, under the platform cache directory in an `artifacts` subdirectory
(`ArtifactStore::under`), one directory per key: the copied artifact files, `meta.json` (status,
diagnostics, artifact metadata, the invocation, the source map, all with paths rather than
session-scoped `FileId`s — see `crate::cache`'s own module documentation for why), and a
`.last-access` marker `ArtifactStore::gc` uses for LRU eviction. Every write lands in a private
temporary directory first and becomes visible with one `rename`; two writers racing on the same key
simply agree, since the content is identical by construction.

Only a successful build is answered from the store. A failed or timed-out one may depend on
something outside the key, such as the child's environment, so the next request runs LilyPond again
and the new result replaces the entry.

### 8.3 The scheduler

One request queue per `BuildTarget` (project root, entry point, profile name). A request arriving
while its target is still **debouncing or waiting for a concurrency permit** coalesces — attaches to
the same round, no cancellation. A request arriving while its target's build **is already running**
supersedes it: the running process is cancelled and every caller already attached rolls forward into
the next round, because a caller asked about *the target*, not one specific, now-stale snapshot of
it. See `crate::scheduler`'s own module documentation for the full reasoning and for why this is a
deliberate reading of two rules — coalescing and superseding — that could otherwise describe
conflicting policies for the same situation.

Two priority levels: `UserInitiated` (pressed Build) and `WatchTriggered` (a rebuild `crate::watch`
triggered for a file that may not even be open). Priority's concrete effect is which queued request
a freed concurrency slot goes to next — a `UserInitiated` request waiting behind several
`WatchTriggered` ones is served first.

### 8.4 The preview/full split

`BuildTier::Preview` forces `BuildProfile::preview` regardless of what a caller's request already
named; `BuildTier::Full` forwards the request's own profile unchanged. Both are ordinary scheduler
targets — the preview tier gets no special cache or concurrency treatment, because the point is that
the *choice* is explicit, not that the mechanism differs. **`BuildProfile::preview` has
`point-and-click` on** (it was off at first), because the profile has to produce the point-and-click
source map, and a profile cheap enough to run on every save that could not feed the editor's
click-to-source would defeat the point. See `crates/lilybuild/CHANGELOG.md`.

### 8.5 Measured performance

On the machine in §1 (macOS, GNU LilyPond 2.26.0), via `crates/lilybuild/benches/pipeline.rs`
(`cargo bench -p lilybuild --bench pipeline`) and a manual CLI timing for the two rows LilyPond
itself dominates:

| Operation | Measured | Target |
|---|---|---|
| `BuildCacheKey::compute`, 1 file | 8.8 µs | — |
| `BuildCacheKey::compute`, 5 files | 39.4 µs | — |
| `BuildCacheKey::compute`, 20 files | 159 µs | < 5 ms |
| `TexteditUri::parse` + `to_span` | 1.4 µs | < 10 µs |
| Scheduler admission, no contention | 5.6 ms | < 2 ms — **not yet met**; see below |
| `lilyforge build`, full, cache miss (small score) | ≈ 640 ms wall | < 1 s, dominated by LilyPond |
| `lilyforge build`, full, cache hit (small score) | ≈ 310 ms wall | as fast as possible |

**The scheduler admission figure exceeds its target, honestly reported rather than adjusted to
meet it.** The benchmark measures a full round trip — debounce (even at `0ms`, a `tokio` timer
still has scheduling granularity), the cache miss path, and `ArtifactStore::put`'s real disk
write — not a hand-isolated "just the queue" number; a future pass narrowing the benchmark to
isolate pure admission latency from the store write it currently includes is recorded as follow-up
work, not silently assumed away.

**The CLI cache-hit figure is dominated by CLI startup, not the cache.** `lilyforge build`
re-discovers the toolchain registry (real process probes of LilyPond) on every invocation; the
`crate::cache::ArtifactStore::get` call itself is the microsecond-scale operation the library-level
numbers above describe. A caller that keeps a `Scheduler` alive across requests (the IDE; `--watch`)
does not pay toolchain rediscovery per build the way a fresh CLI process does.

`-djob-count`: still tolerated by the parser, not enabled by default — it parallelises inside one
LilyPond process in a way the scheduler above does not currently coordinate with.

[`BuildStatus::derive`]: ../crates/lilybuild/src/outcome.rs
[`CommandLine::build`]: ../crates/lilybuild/src/cmdline.rs
[`parse_output`]: ../crates/lilybuild/src/parse.rs
[`BuildMeta::failed_files`]: ../crates/lilybuild/src/parse.rs
[`default_format_for_backend`]: ../crates/lilybuild/src/request.rs
[`compatible_formats_for_backend`]: ../crates/lilybuild/src/request.rs
[`resolve_locale`]: ../crates/lilybuild/src/cmdline.rs
[`crate::artifact::predict`]: ../crates/lilybuild/src/artifact.rs
[`crate::artifact::confirm`]: ../crates/lilybuild/src/artifact.rs

## 9. Related documents

- [POSITION-ENCODING.md](POSITION-ENCODING.md) — §6.5, the conversion this crate performs.
- [TOOLCHAIN.md](TOOLCHAIN.md) — §8.1, the locale finding this crate is bound by.
- [CLI.md](CLI.md) — §4, the `build` command's flags, JSON shape and exit codes.
- [DEPENDENCIES.md](DEPENDENCIES.md) — §3.13, `command-group`.
- [ARCHITECTURE.md](ARCHITECTURE.md) — §3.5, this crate's charter.
