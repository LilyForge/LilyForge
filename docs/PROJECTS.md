# Projects and workspaces

> **Purpose**: the reference for what a project *is* in LilyForge — the manifest, manifest-less
> operation, the include graph and LilyPond's real resolution order, entry-point inference, session
> state, templates, and read-only VCS status. **Audience**: anyone using `lilyproject` as a library,
> anyone scripting `lilyforge project`, and anyone building on the project model.

The component is `crates/lilyproject`.

---

## 1. What a project is

```text
Workspace  ──1:N──▶  Project  ──1:N──▶  ProjectFile
                        │
                        ├──▶ Manifest
                        ├──▶ ProjectIndex ──▶ IncludeGraph
                        └──▶ EntryPoint (0:N, one default)
```

A **`Workspace`** is one or more project roots opened together, sharing a
[`lilycore::vfs::Vfs`]. It has no manifest of its own.

A **`Project`** is a root directory, its manifest (real or synthesised), its file index, its
include graph and its entry points.

A **`ProjectFile`** is one file: a stable `ProjectFileId`, a `VfsPath`, a `FileRole`, a size, a
modification time, and — when content scanning has run — the result of scanning it for `\include`
and `\version`.

A **`CompilationUnit`** is an entry point plus the transitive closure of its resolved includes. This
is the type `lilybuild` consumes; `lilyproject` never builds or parses beyond finding `\include` and
`\version`. `lilyparse::db::Snapshot::compilation_unit_closure` is the *same shape*, computed
independently inside `lilyparse`'s own incremental query engine from tracked inputs a caller
supplies — not a consumer of this type. `lilyparse` still depends on `lilycore` only
(`cargo xtask check-layers` enforces it); wiring a real, resolved `IncludeGraph` from this crate
into `AnalysisHost::set_include_resolution` is `lilyls`'s job (`lilyls::analysis`).

### 1.1 Identity

`ProjectFileId` is interned per `Project`, on the file's path, and is stable across rescans: a file
that is scanned, left unchanged and scanned again keeps its id, and a file deleted and recreated at
the same path keeps its id too — the id identifies a *path*, not an inode. A **rename** is modelled
as the retirement of the old id and the interning of a new one. `lilyproject` does not attempt to
track renames by content similarity: a heuristic here would be wrong at the worst moment (a large
refactor, mid-save), and a delete-then-create is simple, predictable, and correct.

`ProjectFileId` is distinct from `lilycore::id::FileId`: the former identifies a file's membership
in *one* project, the latter identifies a text buffer in the shared `Vfs`, scoped to the whole
session. The same path has one `FileId` in the `Vfs` and, if it is reachable from two open
projects (a shared library directory included by two different scores), a different
`ProjectFileId` in each. `ProjectIndex::vfs_file_id` and `ProjectIndex::by_vfs_file_id` convert
between them explicitly, in both directions.

### 1.2 Roles

| Role | Meaning |
|---|---|
| `Score` | A `.ly` file that is an entry point and is not reached by any `\include` in this project |
| `Included` | Reached through an `\include` from another file in this project |
| `Standalone` | A `.ly`/`.ily` file that is neither included nor a plausible entry point |
| `Output` | Inside the configured output directory, or a build product recognised by extension (`.pdf`, `.svg`, `.midi`, `.mid`, `.ps`, `.eps`, `.png`), wherever it is found |
| `Asset` | A non-LilyPond file that is part of the project: images, `.md`, fonts |
| `Excluded` | Matched by `files.exclude` or by `.gitignore` |

A file may be both included and an entry point. The tie-break, applied by `ProjectIndex`:
`Excluded` outranks everything; short of that, a build-product extension makes it `Output`; short
of that, being included by another file makes it `Included` **even when it is also an entry
point**, because "this file's content is reached from elsewhere" is the more surprising fact to
hide; short of that, being an entry point makes it `Score`; otherwise it is `Standalone`.

---

## 2. The manifest — `lilyforge.toml`

### 2.1 Full key reference

```toml
manifest_version = 2                       # integer; absent is treated as 1, with a warning.
                                           # Write it as 1 unless you use a version-2 key — see §2.3

[project]
name = "sonata-in-c"                       # required; the only required key
title = "Sonata in C"                      # optional
composer = "A. Composer"                   # optional
description = "…"                          # optional
tags = ["piano", "solo"]                   # optional, array of strings

[lilypond]
version = ">=2.24"                         # a lilytool::VersionRequirement spelling: "newest",
                                           # "*", "2.26.0", or ">=2.24"; absent means "newest"

[[entry]]                                  # zero or more; declared entries are always rank 0
path = "score.ly"                          # required, relative to the project root
name = "Full score"                        # optional; defaults to the file name
default = true                             # optional bool; Project::default_entry_point
role = "score"                             # optional, VERSION 2: what kind of output this is.
                                           # "score", "part", "study-score", or any name your
                                           # project uses — an unrecognised one is preserved
                                           # verbatim, never coerced or dropped

[include]
paths = ["lib", "../shared"]               # relative to the project root; resolved to absolute
                                           # paths before use — see §3.2, finding 2

[build]
output-dir = "out"                         # relative to the project root; defaults to "out"
default-profile = "draft"                  # optional; carried, not validated (§6)

[build.profiles.draft]                     # zero or more named profiles
formats = ["svg"]
backend = "svg"
options = { point-and-click = true }       # a bare boolean, string or number per option

[files]
exclude = ["drafts/**", "*.bak"]           # gitignore-style patterns, layered on top of
                                           # .gitignore
include-hidden = false                     # whether the scan descends into hidden entries
```

### 2.2 Parsing is tolerant

A manifest with a defect still yields a usable `Manifest`; the defect becomes a `Diagnostic` in the
`LF1xxx` range (§7) and the affected field takes its default.

- An **unknown key** is a `Warning`, with an edit-distance "did you mean" suggestion against the
  known keys at that level, when the misspelling is close enough to be worth suggesting.
- A **known key of the wrong type** is an `Error`; the field takes its default and parsing
  continues.
- A **missing `project.name`** is an `Error`; the caller that knows the project's directory (`Project::open`)
  applies the directory name as a fallback immediately afterwards, so the project stays
  addressable.
- **Syntactically invalid TOML** is the one hard failure that cannot be walked at all. Even then,
  `Manifest::parse` returns a usable (empty-named) manifest plus one diagnostic carrying the
  parser's own byte-offset span — never a bare message.

### 2.3 Versioning and the degraded mode

`manifest_version` is an integer. `Manifest::CURRENT_VERSION` is **2**.

- **Absent** → treated as `1`, not as the current version. A file that declares no version was
  written before versioning mattered to whoever wrote it, so the oldest format is the only honest
  reading; assuming the current one would silently claim the file uses keys it has never heard of.
  A warning suggests adding the key.
- **Greater than `Manifest::CURRENT_VERSION`** → **degraded, read-only** mode: known keys are
  honoured, unknown ones are preserved verbatim by `Manifest::write`, and a warning names the
  mismatch. Not an error — the alternative is that opening a colleague's project, saved by a
  newer LilyForge, fails outright. A degraded manifest keeps its declared version across a
  round-trip, so the unknown keys preserved alongside it do not start to lie about their format.

#### Version 2 — `[[entry]].role`

Version 2 adds exactly one key: an entry point's output role (§1.2). Without it the software could
tell two entry points apart but could not say what *kind* of output either one was, so "the full
score" and "the second violin part" were the same sort of thing to every surface that had to group,
label or choose between them.

**The version is raised lazily.** `Manifest::write` emits the lowest version that can express what
the manifest actually says — `Manifest::required_version`. A project that never sets a role keeps
`manifest_version = 1` through any number of structured edits, so an older LilyForge goes on reading
it with no `LF1001 unknown key` diagnostic and no degraded mode. Only a project that uses the new
key pays the bump, which is the point at which an older build genuinely cannot represent what the
file says.

There is no data migration, because there is nothing to migrate: absence of a role has a defined
meaning (nobody said), and an inferred entry point never has one — inference has nothing to base a
role on, and guessing "part" from a `parts/` directory is a guess dressed as a fact.

### 2.4 Manifest-less operation

A directory with `.ly` files and no `lilyforge.toml` is a valid project. `Manifest::synthesise`
builds one: `project.name` from the directory name, no declared entries (every entry point is
inferred), no `include.paths`, `build.output-dir` defaulting to `"out"`. The synthesised manifest
is marked `Manifest::is_synthetic` and is **never written to disk** unless the user runs
`lilyforge project init` explicitly — opening a folder to read one file must not leave a new file
behind in it.

### 2.5 Writing

`Manifest::write` round-trips a manifest it did not create: comments and key order in the existing
text survive, because it is built on `toml_edit::DocumentMut` rather than re-serialising the typed
struct from scratch. `lilyforge project init` refuses to overwrite an existing manifest unless
`--force` is given.

That round-trip covers `[[entry]]` and `[build.profiles.*]` too, which the structured editor in the
IDE edits. Both are updated **in place**:

- `[[entry]]` tables are matched **positionally**, since the array is ordered and the manifest's own
  entry list preserves that order — so an entry keeps its own comments as long as it keeps its
  position, and only the surplus is appended or truncated.
- `[build.profiles.<name>]` tables are matched **by name**, so a profile keeps its comments across a
  rename of any *other* profile.
- A key whose value becomes absent (`name = None`, `default = false`, no `role`) is **removed**
  rather than written as an empty or false value: the reference above documents the absence of these
  keys as meaningful, and writing `default = false` on every entry would be both noise and a change
  in what the file says.

The rule this enforces: **the structured editor never regenerates the manifest from a reduced form.**
Each field is applied through its own setter on the manifest that was just read from disk, so there
is no code path that could produce a document the user did not have.

---

## 3. The include graph

### 3.1 The scanner

`IncludeScanner` is a trait. Its original implementation, `LineScanner`, was a deliberately minimal
hand-written character-level scanner; it has been **replaced entirely** by `CstScanner`, which
parses the file with `lilyparse::parse` and reads its `\include`/`\version` directives via
`lilyparse::directives::scan_directives` — real grammar, not a four-token approximation.
`LineScanner` is deleted, not deprecated or kept behind a flag: `cargo xtask check-layers` is what
actually enforces that `lilyproject` may depend on `lilyparse` (its one new dependency) without
inverting the layer graph, not a code comment.

`CstScanner` is verified, over every project fixture in the corpus
(`tests/cst_scanner_equivalence.rs`), to produce a **structurally identical** `IncludeGraph` to
what `LineScanner` produced — except in exactly the case `CstScanner` is demonstrably more
correct: an `\include` written inside a comment or a string literal is never mistaken for a real
one, because the parser never produces an `IncludeStmt` node from text inside either, whereas
`LineScanner`'s token-level scan had to reason about comment/string state by hand. That divergence
is intentional and documented at the call site, not a bug the equivalence test is loosely
tolerating.

Both scanners recognise the same four constructs in substance — `\include`, `\version`, `\score`,
`\book` — but `CstScanner` does so by parsing, so "recognises" now means "the grammar accepts it,"
not "the four-token state machine matched a fixed pattern." Neither attempts
`#(ly:parser-include-string …)`, an include built by string concatenation, or `\include` inside
embedded Scheme — all three are undecidable without evaluating the file, which is `lilyparse`'s
job (and, even there, out of scope — see ADR-0002), not this crate's. When the scanner meets a
construct it cannot follow — an `\include` not immediately followed by a string literal, most
concretely — it records a low-severity note (`LF2001`) rather than silently doing nothing, so the
limitation is visible.

Constraints `CstScanner` still satisfies, all tested: comment-aware (`%` line comments, `%{ … %}`
block comments — verified empirically **not** to nest, see §3.3); string-literal-aware, including
an escaped quote inside the included name; BOM- and line-ending-agnostic (`lilyparse::parse` is
written against `lilycore::text::Text`, which already strips the BOM and never rewrites line
endings); no panics on any input, including invalid UTF-8 and a 100 MiB file (the same `no_panic`
property `lilyparse::parser::parse` itself proves, inherited rather than re-proven here).
`CstScanner` no longer claims `LineScanner`'s single-pass, no-whole-document-copy characteristic:
parsing a file necessarily builds its tree in memory, which is the cost of gaining a real grammar
instead of a four-token approximation.

### 3.2 The resolution order — measured, not assumed

Measured on **GNU LilyPond 2.26.0 on macOS 14.8**, using the method below, and re-verifiable the
same way against a different release. Compiling `inctest/sub/main.ly` from the working directory
`inctest/`, with `-I lib`, and asking for a file that does not exist:

```text
main.ly:2:10: error: cannot find file: `melody.ily'
(search path: `/…/inctest/sub:/…/inctest:<datadir>/ly:<datadir>/ps:<datadir>/scm:
              <datadir>/fonts/otf/:<datadir>/fonts/svg/:lib')
```

Three findings, each of which changes the design of `include::search_order`:

1. **The order is: including file's directory, then the process working directory, then the five
   data-tree directories, then the `-I` entries — last.** A `-I` directory cannot shadow a file the
   data tree already provides.
2. **`-I` entries are stored verbatim and a relative one resolves nothing.** `-I lib` appears in
   the search path as the literal string `lib`. LilyForge therefore always resolves
   `include.paths` to absolute paths before they reach an argument vector —
   `Project::include_paths` never returns a relative one.
3. **The second entry is the process working directory, not the root entry point's directory.** The
   two coincide on a developer's laptop and diverge on a build server. `lilyproject` models "the
   working directory" as **the project root** — the only value it can know without `lilybuild`
   telling it where a build will actually run from. If a future build invocation changes the working
   directory to something else, this resolution and the real compile could diverge; that assumption
   is recorded here rather than hidden.

An unresolved `\include` is an **error that does not stop compilation** — LilyPond continues, and
the errors that follow are consequences. `IncludeGraph` represents an unresolved edge as data
(`UnresolvedInclude`, carrying the searched paths) rather than as a failure, and a file reached
through the data tree is recorded as a `SystemInclude` and is **not** added to the project's file
index — it is not the user's file.

### 3.3 Block comments do not nest

Verified empirically: compiling a file containing

```lilypond
%{ outer %{ inner %} still-in-comment? \include "nope.ly" %}
```

LilyPond 2.26.0 treats the **first** `%}` as closing the comment. Everything after it —
`still-in-comment? \include "nope.ly" %}` — is parsed as live code, producing a syntax error and
then a real (and therefore real-looking) "cannot find file" error for `nope.ly`. `CstScanner`
matches this: `lilyparse`'s mode-stack lexer does not nest block comments either
(`docs/LILYPOND-GRAMMAR.md`), inherited rather than re-implemented by hand the way `LineScanner`
once had to.

### 3.4 Cycles

LilyPond does not diverge on an include cycle; it refuses the repeat. `IncludeGraph` matches this:
cycle detection is a standard three-colour DFS over the resolved edges, and
`IncludeGraph::compilation_unit_of` never visits a file twice, so a cycle terminates the walk
rather than looping. Every cycle found is also reported as a `Warning` (`LF3001`) naming the files
in it.

### 3.5 Entry-point inference

A `.ly` file is a candidate entry point when it is not included by any other file in the project.
`.ily` files are never inferred as entry points (they may be *declared* as such; the manifest
wins). Candidates are ranked:

1. Declared in the manifest — always rank `0`, always an entry point, in manifest order.
2. Contains a top-level `\score` or `\book` token (the scanner's own presence check, not a
   structural one).
3. Named like the project (case-insensitively), or `main`, or `score`.
4. At the project root rather than in a subdirectory.
5. Lexicographic, as the final, deterministic tie-break.

A project with no entry point is normal (a library of `.ily` files); a project with many is normal
too (a score and its parts). `Project::default_entry_point` returns the manifest's `default = true`
entry, or the rank-`0` candidate, or `None`.

---

## 4. The incremental index

`ProjectIndex::apply` takes a batch of `lilycore::vfs::FileEvent`s and returns an `IndexDelta`
naming what changed. The scan-time configuration (`files.exclude`, `files.include-hidden`,
`build.output-dir`, `include.paths`, the data tree) is cached from the manifest at the last
`ProjectIndex::rebuild` and reused for incremental classification — `apply` does not need the
manifest passed to it again, and a change to `lilyforge.toml` is instead reported through
`IndexDelta::manifest_reloaded`, leaving the actual reload (and the decision whether it requires a
full `rebuild`) to the caller, which owns the `Manifest`.

- A **content change** rescans exactly that file. If its resolved `\include` set is unchanged
  (compared spelling by spelling), nothing about the graph is recomputed — only the file's own
  cached `ScanResult` is replaced. If it changed, the file's outgoing edges are re-resolved and the
  affected entry points are reported.
- A **create** classifies and interns one file; a **delete** retires its id, which is enough for
  `by_id` on a stale edge to answer `None` — the "converted to unresolved" contract, without
  rewriting every edge eagerly.
- A **rename** is applied as a delete of the old path and a create of the new one, in the same
  batch.
- Every `IndexDelta` is sorted by id and deduplicated, so two runs over the same events agree byte
  for byte.

---

## 5. Session state

Three files, all written through `lilycore::config::write_atomic` (temp file, `fsync`, rename)
rather than a second hand-rolled atomic writer:

- **`<project root>/.lilyforge/session.json`** — `SessionState`: open files with cursor, selection
  and scroll position, the last build profile and entry point used, and an **opaque** `layout` JSON
  value this crate never interprets — the panel layout belongs to the GUI, and giving it a shape
  here would be domain logic leaking the wrong way.
- **`<platform data dir>/recent-projects.json`** — `RecentProjects`, bounded to 20 entries and
  de-duplicated by path; entries whose directory no longer exists are pruned on load.
- **`<platform data dir>/trusted-projects.json`** — `TrustStore`: the canonical roots of the
  projects the user has allowed to run code. Kept outside the projects so that none can approve
  itself (`docs/SECURITY-BUILD.md` §2.2).

A session file that cannot be read or does not parse is **deleted** and reported at
`Severity::Warning`; losing cursor positions must never prevent opening a project.
`SessionState::SAVE_DEBOUNCE` (500 ms) is a documented budget a caller is expected to honour —
`lilyproject` has no event loop of its own to debounce with. `.lilyforge/` is always
`FileRole::Excluded` from the file index and is added to a project's `.gitignore` by
`lilyforge project init`.

---

## 6. The manifest–build seam

`manifest::ProfileSpec` is the **manifest representation** of a build profile: strings, booleans, a
small map of options, carried but never validated — `lilyproject` does not know what the installed
LilyPond supports, and validating a profile requires exactly that knowledge.
`lilybuild::BuildProfile` is the checked form, verified against `lilytool::Capabilities`. The two
types are deliberately different; `lilyproject` never acquires a dependency that would let it
validate a profile itself.

---

## 7. Templates

Six templates under `crates/lilyproject/templates/`, embedded into the binary with `include_str!`
so a template is available even to a library user with nothing but a `MemoryFileSystem` behind
them:

| Id | Content |
|---|---|
| `solo` | One staff, one instrument, a `\header` and a `\layout` |
| `piano` | `PianoStaff`, two staves, pedal marks |
| `quartet` | Four staves in a `StaffGroup`, plus separate part entry points sharing a library file |
| `satb` | Four vocal staves with `\lyricmode` and a piano reduction |
| `leadsheet` | Melody, `\chordmode`, lyrics |
| `orchestral` | A conductor score and generated part entry points, with a checked-in `lilyforge.toml` declaring `include.paths = ["lib"]` — the one template whose parts resolve their shared music through `-I` rather than a relative `\include`, which is the point of it |

Instantiation is **literal substitution of `{{title}}`/`{{composer}}`/`{{instrument}}`
placeholders** — not a template language. Every template is proved to compile with a real
LilyPond, with no warnings, by a gated test in `crates/lilyproject/src/template.rs`.

---

## 8. Read-only VCS status

Through `gix` (`docs/DEPENDENCIES.md` §3.12), never `git2` and never shelling out to a `git`
binary. **No writes, ever** — no `add`, no `commit`, no configuration change. `vcs_status` never
fails: no repository, a repository this build's `gix` cannot read, a corrupt index, and
cancellation all degrade to `VcsStatus::Unavailable { reason }` rather than an error reaching the
user as a failure to open their project. `VcsCache` holds the result with explicit invalidation,
because status is expensive relative to how often a UI wants to show it, and is computed lazily —
never during `Project::open`.

**Known limitation**, stated rather than hidden: `FileStatus::Staged` and `FileStatus::Conflicted`
are reported on a best-effort basis. The classification here comes from `gix::Repository::status`'s
default worktree-versus-index comparison, which reliably distinguishes `Untracked`, `Modified` and
`Clean`; a full index-versus-`HEAD` comparison for the staged/conflicted distinction is not yet
wired up, and a file that is actually staged is currently reported as `Modified` — the closest
correct answer, not a wrong one.

---

## 9. Diagnostic codes

`lilyproject` raises diagnostics under the `LF` producer prefix
(`lilycore::diagnostic::CodeProducer::LilyProject`, added additively to `lilycore` — see its
`CHANGELOG.md`).

| Code | Severity | Meaning |
|---|---|---|
| `LF1001` | Warning | Unknown manifest key |
| `LF1002` | Error | Missing required manifest key |
| `LF1003` | Error | Manifest key of the wrong type |
| `LF1004` | Warning | `manifest_version` absent |
| `LF1005` | Warning | `manifest_version` newer than this build understands (degraded mode) |
| `LF1006` | Error | `lilyforge.toml` is not syntactically valid TOML |
| `LF1007` | Error | `[[entry]]` missing its required `path` |
| `LF1101` | Warning | A subtree could not be read during the workspace walk and was skipped |
| `LF1102` | Warning | A symbolic link would leave the project root and was not followed |
| `LF1103` | Warning | The workspace walk stopped early at a configured bound |
| `LF2001` | Hint | The include scanner saw a construct beyond what it can follow |
| `LF2002` | Hint | A `\version` statement repeats or is malformed |
| `LF3001` | Warning | An include cycle |
| `LF3002` | Error | An `\include` that did not resolve to any file |
| `LF4001` | Warning | The session file was corrupt and was discarded |

---

## 10. API shapes worth knowing

Each of these is not the obvious signature, and the reason matters to a caller.

- **`Project::open` and `Workspace::add_project` take `vfs: &mut Vfs`, not `&Vfs`.** Interning a
  `lilycore::id::FileId` for the manifest and for every content-scanned source — which every
  `Span` in a diagnostic or `IncludeSite` needs — requires `Vfs::file_id(&mut self, …)`. A shared
  reference cannot do this.
- **`OpenOptions` has a `datadir: Option<VfsPath>` field**. Resolving an `\include` into the
  LilyPond data tree needs a concrete data-tree path, which comes from a `lilytool::Toolchain` the
  caller has already selected; threading a whole `Toolchain` through `OpenOptions` would couple the
  domain model to a toolchain object it only ever uses for one path, so callers pass the path
  directly.
- **`IncludeGraph::compilation_unit_of` takes only `entry`**, not `entry` plus a `&ProjectIndex` —
  the graph already carries everything the traversal needs once it is built.
- **A seventh `CodeProducer` variant, `LilyProject` (prefix `LF`)**, added to `lilycore` additively,
  on the same precedent as `LilyCore`'s own: `lilycore`'s original producer list predates a crate
  that needs to raise its own diagnostics. An early plan called the prefix `PJ`; `PJ` never existed
  in the committed code, and `LF` is what stands.
- **An unresolved `\include` is a diagnostic, `LF3002` (§9)** —
  [`UnresolvedInclude`](../crates/lilyproject/src/include.rs) is data first, and this is the one
  place it becomes a [`Diagnostic`](../crates/lilycore/src/diagnostic.rs).
- **`Vfs` gains a `filesystem()` accessor**, added to `lilycore` additively, because
  `lilyproject::scan` needs to list directories and read metadata — none of which is a tracked
  buffer reachable through `Vfs::contents`.

---

## 11. Related documents

- [ARCHITECTURE.md](ARCHITECTURE.md) §3.4 — this crate's charter.
- [SNIPPETS.md](SNIPPETS.md) — the scoped snippet data also owned by `lilyproject`.
- [PROJECT-GENERATION.md](PROJECT-GENERATION.md) — generated projects, the other way to start one beside the templates.
- [CLI.md](CLI.md) §4.5 — the `project` command group.
- [DEPENDENCIES.md](DEPENDENCIES.md) §§3.10–3.12 — `toml_edit`, `ignore`, `gix`.
- [POSITION-ENCODING.md](POSITION-ENCODING.md) — why every span in this crate is UTF-8 byte
  offsets, with no exception.
- `fixtures/README.md` — the project-tree fixtures under `fixtures/projects/`.
