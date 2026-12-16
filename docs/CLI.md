# The command-line interface

> **Purpose**: the reference for `lilyforge` — global options, every command, the `--json` shapes
> and the exit codes. **Audience**: anyone scripting LilyForge, and anyone adding a command.

---

## 0. The standing rule

**Every capability has a CLI subcommand that exposes it, documented here.**

That is not bookkeeping. [ARCHITECTURE.md](ARCHITECTURE.md) §3.13 makes this binary the enforcement
mechanism for [ADR-0004](adr/0004-logic-in-rust.md): *a feature that cannot be driven from the CLI
has logic in the GUI, and that is a defect.* A capability with no subcommand is a capability that
has not been proved to live in Rust.

Concretely, a change that adds a command adds:

1. a module under `apps/lilyforge-cli/src/cmd/` and one variant of `Commands`;
2. its response types in `apps/lilyforge-cli/src/json.rs`, as `serde` types and never as `json!`
   literals;
3. a section in §4 below;
4. any new exit code, in `apps/lilyforge-cli/src/exit.rs` **and** in the table in §3.

**The groups**: `toolchain`, `config`, `fixtures` (gated on the `fixtures` feature), `project`,
`build`, `convert`, `fmt` and `check` (built directly on `lilyparse` rather than on a real LilyPond
invocation), `grob`, `search`, `target`, `catalog`, `artifact`, `docs`, `snippet`, `transform`,
`midi` and `playback` — one section each in §4.

---

## 1. The two output contracts

**Standard output carries the answer.** Human-readable text, or — with `--json` — **exactly one JSON
document and nothing else**. No banner, no progress, no warning, not a blank line.

```bash
lilyforge toolchain list --json | jq '.toolchains[0].version'
```

has to work, and has to keep working after every new command.

**Standard error carries everything else.** Diagnostics, `tracing` output, progress, the
installation advice printed when no LilyPond is found, and the usage message when no subcommand is
given.

An integration test asserts the first contract on every command that has a document.

**The one documented exception: `lilyforge build --watch --json`.** Watch mode runs until
interrupted and has more than one answer to give — one per rebuild — so it streams
**newline-delimited JSON**: one compact (not pretty-printed) JSON document per line, one line per
rebuild, for as long as the process runs. This is the only command in the whole CLI where more than
one JSON value legitimately appears on standard output in one invocation, and it is called out here
so that the exception is a stated part of the contract rather than a surprise a script discovers by
having its `jq` pipeline fail on the second line. See §4.6.

---

## 2. Global options

Accepted before or after the subcommand: `lilyforge toolchain list --json` and `lilyforge --json
toolchain list` are the same command.

| Option | Effect |
|---|---|
| `-V`, `--version` | Print the CLI, workspace, build and LilyPond versions, then exit |
| `-h`, `--help` | Print help and exit |
| `--config <PATH>` | Read this file as the highest-precedence configuration layer. A path that does not exist is an error |
| `--lilypond <PATH>` | Use this LilyPond and search for no other. May name the executable, its directory, or an installation prefix |
| `--log-level <LEVEL>` | `off`, `error`, `warn`, `info`, `debug` or `trace` |
| `--log-file <PATH>` | Also write a rotating daily log here |
| `--json` | Emit one JSON document on standard output instead of prose |
| `--no-color` | Never colour the output |
| `-v`, `--verbose` | `-v` is `debug`, `-vv` is `trace`. Conflicts with `--quiet` |
| `-q`, `--quiet` | Log nothing but errors |

**Colour** is used only when standard output is a terminal, `--no-color` was not given, and
`NO_COLOR` is unset. Per [no-color.org](https://no-color.org), the *presence* of `NO_COLOR` disables
colour whatever it is set to. JSON output is never coloured.

**Logging** goes to standard error and defaults to `warn` in this binary, which is quieter than the
`info` that `lilycore`'s configuration defaults to. A command whose log is a person's terminal
should not open with a line about `tracing` having been initialised. Setting a level by flag or in a
configuration file overrides it, and `LILYFORGE_LOG` overrides everything for per-module filtering.

**`--log-level` and `--log-file` are applied as the `runtime` configuration layer**, so `lilyforge
--log-level debug config show` reports `log.level` as having come from the command line.

---

## 3. Exit codes

Defined once in `apps/lilyforge-cli/src/exit.rs`, and the `--help` epilogue is generated from that
enum so the two cannot drift.

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | LilyForge failed |
| `2` | The command line was not valid |
| `3` | No suitable LilyPond installation was found |
| `4` | The operation produced errors in the user's input |
| `5` | `grob diff` found a change that violates the supplied (or default) policy |
| `6` | An analysis (`grob collisions|spacing|explain|diff`) is incomplete as a whole result (partial, unsupported, or unavailable) |
| `7` | `grob eval` was refused by the trust policy |
| `8` | `grob eval` exceeded its timeout |
| `9` | The name given does not exist: a catalogue name, a build target, an output file |
| `10` | `transform` declined: the selection is unsupported, its meaning cannot be established, a parameter is invalid, or there is nothing to change |
| `11` | `transform` planned an edit that re-analysis contradicts; nothing was written |
| `12` | `playback play` had no output to play through, or lost it while playing |
| `130` | Cancelled by a signal |

### Why `1` and `4` are different codes

This distinction is the reason the table exists. A script has to be able to tell **"LilyForge
broke"** from **"your score has errors"**, because the two demand opposite responses: the first is a
bug report, the second is a normal working day.

Collapsing them makes every pipeline treat a compiler diagnostic as an infrastructure failure — or,
worse, treat an infrastructure failure as a compiler diagnostic and carry on.

**A build that only warns exits `0`.** LilyPond itself exits `0` for a score that compiled with
warnings, and `lilyforge build` preserves that: `BuildStatus::SucceededWithWarnings` maps to exit
`0`, with the warnings listed in the output. This is the case a script is most likely to get wrong,
by treating any diagnostic at all as a reason to fail; `docs/BUILDS.md` §1.1 has the full exit-code
table LilyPond itself was measured against.

### `130` and cancellation

`130` is `128 + SIGINT`, the shell convention. The first Ctrl-C (or `SIGTERM`) cancels the root
cancellation token: in-flight work sees it, **kills its child processes**, unwinds, and the process
exits `130` having cleaned up. A second signal terminates immediately, because a user pressing
Ctrl-C twice has said the first one did not work.

---

## 4. Commands

### 4.1 `lilyforge --version`

Prints four lines: this binary, the workspace, what it was built from, and the LilyPond that would be used. The first thing
to paste into a bug report.

```console
$ lilyforge --version
lilyforge 0.0.0
workspace 0.0.0
build     0.0.0 (unknown commit, debug, aarch64-apple-darwin)
lilypond  2.26.0 (/opt/homebrew/bin/lilypond)
```

Discovers a toolchain, because that is what was asked for. Nothing else in startup does.

```jsonc
{
  "cli": "0.0.0",
  "workspace": "0.0.0",
  "lilypond": "2.26.0",              // omitted when none was found
  "lilypond-binary": "/opt/homebrew/bin/lilypond",
  "build": {
    "commit": "…",                   // omitted unless the build was told it
    "source": "clean",               // clean, dirty or unknown
    "profile": "release",
    "target": "aarch64-apple-darwin",
    "source-date-epoch": 1700000000  // omitted unless the build was given one
  }
}
```

---

### 4.2 `lilyforge toolchain`

See [TOOLCHAIN.md](TOOLCHAIN.md) for what discovery does and why.

#### `toolchain list`

Every installation found, newest first, with the default marked `*`. Exits `0` when there is at
least one, and **`3` when there is none** — with the platform's installation instructions on
standard error. The JSON document is emitted either way, so `--json` is parseable in both outcomes.

```console
$ lilyforge toolchain list
* 2.26.0 /opt/homebrew/bin/lilypond
  data tree       /opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0
  guile           3.0.11
  found via       a directory on PATH
  identified      the Scheme interface
```

```jsonc
{
  "toolchains": [
    {
      "version": "2.26.0",
      "binary": "/opt/homebrew/bin/lilypond",
      "datadir": "/opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0",
      "guile-version": "3.0.11",     // omitted when not reported
      "discovered-via": "path",      // explicit | environment | path | platform-location
      "identified-via": "scheme",    // scheme | version-output
      "is-default": true
    }
  ],
  "rejected": [                      // always present, possibly empty
    { "path": "…", "source": "path", "reason": "…" }
  ],
  "unresolved": [                    // always present, possibly empty
    { "value": "/gone/lilypond", "source": "environment", "reason": "…does not exist" }
  ]
}
```

**`rejected` is the field that answers "why isn't my LilyPond detected?"** — a candidate that was
executed and turned out not to be LilyPond.

**`unresolved` answers a different question**: *the LilyPond I named is not there*. It holds paths a
**user** expressed — `--lilypond`, or `LILYFORGE_LILYPOND` — that resolve to no executable at all,
which would otherwise be dropped in silence while a lower precedence layer quietly took over. It is
shown even when installations *were* found, because that is exactly the case where it would be
invisible.

#### `toolchain info [--path <PATH>]`

Everything about one installation, including every `-d` option with its default. Defaults to the one
that would be used. Exits `3` if there is no such installation.

The JSON is `toolchain list`'s summary flattened in, plus:

```jsonc
{
  "scm-dir": "…/scm",
  "ly-dir": "…/ly",
  "companions": {
    "convert-ly": "/opt/homebrew/bin/convert-ly",
    "missing": []                    // the ones looked for and not found
  },
  "capabilities": {
    "backends": ["ps", "cairo", "svg"],
    "formats": ["pdf", "svg", "png", "ps", "eps"],
    "options": [{ "name": "crop", "default": "#f" }],
    "option-count": 54,
    "missing-required": [],          // non-empty is a real finding
    "probed-at-unix-ms": 1785000000000,
    "probe-age-seconds": 12
  }
}
```

Option defaults are **the Scheme datum LilyPond printed**, verbatim: `#f` rather than `false`, `'()`
rather than an empty list, `"a4"` **with** its quotation marks.

#### `toolchain check`

Exits `0` with a one-line confirmation, or **`3`** with the platform's installation instructions on
standard error. What a CI job or a first-run screen asks.

```jsonc
{
  "usable": false,
  "rejected": [ … ],
  "unresolved": [ … ],
  "advice": "Install LilyPond with `brew install lilypond`, or …"
}
```

#### `toolchain refresh`

Discards every capability-cache entry and probes again.

```jsonc
{ "entries-removed": 1, "cache-dir": "…/toolchain", "toolchains": [ … ] }
```

#### `toolchain add <PATH> [--label <LABEL>]`

Remember an installation discovery did not find on its own — an application bundle, an installation
prefix, a `bin` directory, or the executable itself, all four of which `lilytool` accepts because
all four are things people paste.

**Registers a reference.** Nothing is downloaded, copied or installed, ever. The path is probed
before it is recorded, so a path that is not a LilyPond is refused here with `lilytool`'s own reason
(exit `3`) rather than written down and reported as broken on every later run.

Registering an alias or symlink of an installation that is already known says so and changes
nothing, rather than producing a second entry for one installation.

```jsonc
{ "registered": true, "already-known": false,
  "binary": "/opt/lilypond-2.24/bin/lilypond", "version": "2.24.4",
  "label": "stable", "registrations-file": "…/toolchains.json" }
```

#### `toolchain forget <PATH>`

Drop a manual registration. **Never deletes software**: the installation stays on disk, and if
automatic discovery can see it, it stays in the list — it simply stops being one you declared.
Exits `9` if that path was not a registration.

#### `toolchain label <PATH> [LABEL]`

Give an installation a name, or clear the one it has by omitting `LABEL`. Labelling an installation
discovery found implicitly registers it: you have expressed an opinion about it, which is what a
registration is. Never changes binary identity.

#### `toolchain use <PATH> [--scope user|workspace] [--target <TARGET>] [--project <PATH>]`

Bind a scope to one installation. `--scope user` writes your own `config.toml`; `--scope workspace`
writes the project's `.lilyforge/config.toml`, and with `--target` binds only that build target.

The same two files the IDE writes, so a binding set here is the binding the IDE reads and vice
versa. **No binding is ever written to `lilyforge.toml`**: a binding is an absolute path on this
machine, and the manifest is shared with collaborators.

#### `toolchain unset [--scope user|workspace] [--target <TARGET>] [--project <PATH>]`

Clear a scope's binding, so the next layer down decides.

#### `toolchain resolve [PATH] [--target <TARGET>]`

**Why this LilyPond?** — the whole precedence chain, in descending order, including the layers that
said nothing.

```console
$ lilyforge toolchain resolve
Resolving `>=2.24`
  an override for this build only    not-configured
  this build target's own binding    not-configured
  the project's default              unresolved: /opt/lilypond-2.24/bin/lilypond
      refusing to execute /opt/lilypond-2.24/bin/lilypond: it does not exist
  your user default                  not-configured
  automatic discovery                selected: /opt/homebrew/bin/lilypond

uses: LilyPond 2.26.0 at /opt/homebrew/bin/lilypond
note: A binding names a path that is not there, so this is a fallback rather than the
      installation that was asked for.
```

```jsonc
{
  "requirement": ">=2.24",
  "selected": { "version": "2.26.0", "binary": "…", … },
  "is-fallback": true,
  "has-unresolved-binding": true,     // true even when a lower layer then supplied one
  "steps": [
    { "scope": "session",   "describes": "an override for this build only",
      "outcome": "not-configured" },
    { "scope": "workspace", "describes": "the project's default",
      "binary": "…", "outcome": "unresolved", "reason": "…" },
    { "describes": "automatic discovery", "binary": "…", "outcome": "selected" }
  ]
}
```

`has-unresolved-binding` is the field that answers *"why am I getting builds from a LilyPond I did
not ask for?"*. It is `true` whenever some layer named a path that is not there, **even when a lower
layer then supplied a usable installation** — which is exactly the state that used to be reported as
nothing at all.

---

### 4.3 `lilyforge config`

#### `config show`

The fully resolved configuration, **with each value annotated by the layer that supplied it**.
`default` means nobody set it, which is an answer rather than a missing one.

```console
$ lilyforge config show
Settings
  log.format              compact  (default)
  log.level               debug    (runtime)
  position_encoding       utf-16   (default)
  watcher.debounce_ms     200      (default)

Files
  user       ~/Library/Application Support/LilyForge/config.toml  absent
```

```jsonc
{
  "settings": [{ "key": "log.level", "value": "debug", "layer": "runtime" }],
  "files":    [{ "layer": "user", "path": "…", "exists": false }],
  "problems": [{ "key": "…", "layer": "…", "code": "LC0002",
                 "severity": "warning", "message": "…" }]
}
```

The settings list is flattened from the resolved struct, so a newly added setting appears without
anyone remembering to add a line.

#### `config path`

Where the configuration, cache and data directories are on this platform, and every configuration
file location whether or not it exists.

#### `config schema`

The JSON Schema for the configuration, **generated from the Rust types**
([DEPENDENCIES.md](DEPENDENCIES.md) §3.8). The IDE's Settings dialog is built from it. The schema is
the whole answer, so it goes to standard output in both modes.

The type it describes is `lilybridge::config::WorkbenchConfig`, not `lilycore::config::CoreConfig`:
`log`, `watcher` and `position_encoding` as before, plus `appearance`, `editor`, `build` and
`toolchain`. `config show` and the Settings dialog therefore list the same settings.

#### `config set <KEY> <VALUE> [--scope user|workspace] [--project <PATH>]`

Write one setting at one scope. `VALUE` is parsed as TOML — `2`, `true`, `2.5`, `"dark"` — and a
bare word that is not a TOML scalar is taken as a string, because that is what somebody typing
`config set appearance.theme dark` means.

The merged document is validated *before* it reaches disk, and a value the schema refuses is
reported with the schema's own message. The write is atomic.

A project's configuration holds only what a project may decide: appearance, editor, build, toolchain
and watcher settings, the position encoding and the playback speed. `--scope workspace` refuses any
other key, and one already in the file is ignored and reported by `config show`.

```console
$ lilyforge config set editor.tab-size 4
~/Library/Application Support/LilyForge/config.toml: editor.tab-size = 4
```

#### `config unset <KEY> [--scope user|workspace] [--project <PATH>]`

Remove one setting at one scope, so the next layer down decides — *Reset at this scope*, headlessly.
A key nobody set is a no-op, which is the honest answer.

#### `config fonts [--all]`

The font families installed on this computer, as the IDE's editor font setting lists them: the
monospaced ones, or with `--all` every family, each marked `monospaced` and `ligatures` where that
applies. The names are the ones `config set editor.font-family` takes.

```console
$ lilyforge config fonts
  Fira Code  (ligatures)
  Menlo
  Monaco
```

```jsonc
{ "families": [{ "name": "Fira Code", "monospaced": true, "ligatures": true }] }
```

The list comes from the platform's font folders, read with `read-fonts`
([DEPENDENCIES.md](DEPENDENCIES.md) §3.32). A computer with no readable fonts prints a sentence
saying so and exits `0`.

---

### 4.4 `lilyforge fixtures`

**Present only in a build with the non-default `fixtures` feature:**

```bash
cargo build --features fixtures
```

`lilyfixtures` is test support, and [ARCHITECTURE.md](ARCHITECTURE.md) §2.1(6) says test support
never ships in a product. Behind an optional, non-default feature it does not: a plain `cargo build`
produces a `lilyforge` with no fixture code in it. The corpus is located relative to the workspace,
so the command is only meaningful in a checkout anyway — which is exactly when a contributor turns
the feature on. `layers.toml` permits the edge on precisely those terms, and `cargo xtask
check-layers` checks both.

#### `fixtures list [--category <C>] [--tag <T>] [--expectation <E>] [--id <ID>]`

The corpus. All four filters are repeatable; a name that no category or expectation has is an error
rather than a filter that silently selects everything.

```console
$ lilyforge fixtures list --category minimal
5 of 116 fixtures in /…/fixtures
  minimal/bare-note      compiles   smallest
  minimal/empty-music    compiles-with-warnings   smallest empty
```

```jsonc
{
  "root": "/…/fixtures",
  "manifest-version": 1,
  "total": 116,
  "fixtures": [{ "id": "…", "category": "…", "path": "…", "description": "…",
                 "expectation": "compiles", "reason": "…", "tags": ["…"] }]
}
```

#### `fixtures verify [same filters]`

Compiles each selected fixture with a real LilyPond and checks the outcome against the declared
expectation. **Exits `4` on any disagreement** — the corpus is the user's input and it is what is
wrong — and `3` if there is no LilyPond to compile with.

```jsonc
{
  "lilypond": "2.26.0",
  "checked": 116,
  "agreements": 116,
  "disagreements": [{ "id": "…", "declared": "compiles",
                      "observed": "compiles-with-warnings", "detail": "…" }]
}
```

This is how the verification requirement of the fixture corpus is met, and it is a useful regression
check against a new LilyPond release. See [fixtures/README.md](../fixtures/README.md).

---

### 4.5 `lilyforge project`

See [PROJECTS.md](PROJECTS.md) for the domain model these commands expose: the manifest, the file
index, the include graph, entry-point inference and read-only VCS status.

Every subcommand below takes an optional `PATH` argument — the project root — defaulting to the
current directory, and resolves it against the working directory when it is relative. `info`,
`files` and `includes` open the project with content scanning on, so they discover a toolchain (to
resolve `\include`s reaching the LilyPond data tree) the same way `toolchain list` does.

#### `project init [PATH] [--force] [--dry-run]`

Write a `lilyforge.toml` for an existing directory, inferring `project.name` from the directory
name. Refuses an existing manifest unless `--force` is given; `--dry-run` prints what would be
written without writing it. Exits `1` (not `4`) when it refuses to overwrite — the manifest itself
is not the problem, the command line asking to clobber it is.

```jsonc
{
  "root": "/…/sonata-in-c",
  "path": "/…/sonata-in-c/lilyforge.toml",
  "written": true,
  "dry-run-content": "…"           // present only with --dry-run, and then `written` is false
}
```

#### `project new <PATH> --template <ID> [--title …] [--composer …] [--instrument …]`

Instantiate a template into a new directory. Refuses a target that exists and is not empty. An
unknown `--template` **exits `4`** — the user's input, not LilyForge, is what is wrong — and lists
the available ids on standard error.

```jsonc
{ "root": "/…/my-piece", "template": "solo", "files": ["/…/my-piece/score.ly"] }
```

#### `project info [PATH]`

The resolved project: manifest origin and diagnostics, the LilyPond requirement and which
installation satisfies it, file counts by role, every entry point with its origin and rank, the
output directory, and read-only VCS status.

```jsonc
{
  "root": "/…/sonata-in-c",
  "name": "sonata-in-c",
  "manifest-origin": "real",           // "real" | "synthetic"
  "manifest-diagnostics": 0,
  "lilypond-requirement": ">=2.24.0",
  "satisfying-toolchain": "2.26.0",    // omitted when none was found
  "file-counts": [{ "role": "score", "count": 1 }],
  "entry-points": [
    { "path": "…/score.ly", "name": "Full score", "origin": "declared", "rank": 0, "default": true }
  ],
  "output-dir": "/…/sonata-in-c/out",
  "vcs": {
    "available": true,
    "branch": "main",                  // omitted on a detached HEAD
    "head": "324d9bd",
    "dirty": false
  }
}
```

`vcs.available: false` carries `reason` instead of `branch`/`head`/`dirty` — no repository, no
`git`-readable index and a corrupt one all degrade to this shape rather than failing the command.

#### `project files [PATH] [--role <ROLE>] [--include-excluded]`

The file index as a table. `--role` is one of `score`, `included`, `standalone`, `output`, `asset`,
`excluded`; excluded files are omitted unless `--include-excluded` is given.

```jsonc
{
  "root": "/…/sonata-in-c",
  "files": [
    { "path": "/…/score.ly", "role": "score", "is-entry-point": true, "is-included": false, "size": 412 }
  ]
}
```

#### `project includes [PATH] [--entry <PATH>] [--tree | --flat]`

The include graph for one entry point, defaulting to the project's default entry point.
`--tree` draws the hierarchy in human mode; `--flat` (the default) lists the compilation unit.
**The JSON document is the same either way** — it is always the flat compilation unit plus the
resolved data-tree includes and the unresolved ones with their searched paths, because `--tree`
is a rendering choice, not a different answer. Unresolved includes are shown with the paths that
were searched, because that is the question a user asking about them actually has.

```jsonc
{
  "root": "/…/orchestral-piece",
  "entry": "/…/score.ly",
  "files": ["/…/score.ly", "/…/lib/flute.ily", "/…/lib/violin.ily"],
  "system-includes": [],
  "unresolved": [
    { "from": "/…/score.ly", "spelling": "missing.ily", "searched": ["/…", "/…/lib", "…"] }
  ]
}
```

The IDE's include navigation reads the same graph through `project/include-graph`, which
additionally returns the *walk* — one node per include site, each carrying the spelling, the file it
is written in and its source span, with a node's status distinguishing a resolved include from a
data-tree one, an unresolved one, the edge that closes a cycle, and a file already expanded
elsewhere. That extra shape exists because a panel navigates to include *sites*; `--tree` here draws
the same walk for a reader.

#### `project templates`

The six embedded templates with their descriptions.

```jsonc
{
  "templates": [
    { "id": "solo", "name": "Solo instrument", "description": "One staff, one instrument, a \\header and a \\layout" }
  ]
}
```

#### `project generate <PATH> (--spec <FILE> | --preset <ID>) [--dry-run [--print]] [--save-spec]` / `project generate (--spec <FILE> | --preset <ID>) --emit-spec`

Generates a multi-file score and parts project from an instrumentation specification — TOML, or
JSON when the file ends in `.json` — or from a preset, and writes it as the new folder `PATH`. The
specification format, the generated source and the creation guarantee are
[PROJECT-GENERATION.md](PROJECT-GENERATION.md).

- `PATH` must not exist, or must be an empty folder whose parent exists. The project is written in a
  hidden staging folder and renamed into place: all files, or none.
- `--dry-run` writes nothing and prints the file tree and targets; `--print` adds every file's exact
  content.
- `--save-spec` also writes the specification into the project as `instrumentation.toml`.
- `--emit-spec` prints the specification as TOML (JSON with `--json`) and stops — the way to start
  editing a preset: `lilyforge project generate --preset orchestra --emit-spec > instrumentation.toml`.

Every problem is written to standard error as `error:` or `warning:`, the field's path, the message
and the stable code. The command builds nothing: `lilyforge build PATH` and `lilyforge build PATH
--entry parts/<player>.ly` compile the targets the generated manifest declares.

Exit `0` on success or a dry run; `4` when the specification cannot be read, has errors, or the
destination is occupied (`refusal` names why), with nothing written; `9` for an unknown preset; `1`
when the filesystem refused, with nothing left at `PATH`.

```jsonc
{
  "root": "/scores/quintet",
  "written": true,
  "problems": [],                       // SpecProblem: severity, code, path, message
  "project": {
    "files": [{ "path": "score.ly", "kind": "full-score", "contents": "\\version \"2.24.0\"\n…" }],
    "targets": [{ "entry": "score.ly", "name": "Full score", "role": "score", "default": true }],
    "warnings": []
  },
  "refusal": null                       // or "project.create.not-empty", …
}
```

#### `project instruments`

The instrument catalogue — each entry's id, family and the complete instrument specification it
adds — and the presets `generate --preset` accepts.

#### `project metadata <FILE>`

The headless equivalent of the IDE's Metadata Explorer (`project/metadata` over the bridge):
every `\header`/`\paper`/`\layout` block's raw fields at every level (file, `\book`, `\bookpart`,
`\score`), the `\book`/`\bookpart`/`\score` structure itself, and the statically inferred context
hierarchy when `FILE`'s own `\version` names a line this crate has a builtin database for. Values
are reported exactly as written — a string is not unquoted, a compound value's structure is not
resolved — never a merged "effective" value across levels; see
`crates/lilybridge/src/dto/metadata.rs`'s own module doc for why that resolution is deliberately
not computed. `context-tree` is omitted from the JSON document entirely when no context tree could
be built (an unrecognised or missing `\version`), never reported as an empty-but-complete tree.

```jsonc
{
  "file-assignments": [{ "name": "mypiece", "value": "\\relative c' { c d e f }" }],
  "books": [
    {
      "header": [{ "name": "title", "value": "\"Example\"" }],
      "paper": [],
      "layout": [],
      "book-parts": [],
      "scores": [{ "header": [], "paper": [], "layout": [] }]
    }
  ],
  "top-level-scores": [],
  "context-tree": {
    "nodes": [
      { "context-type": "Staff", "line": 4, "column": 3, "nesting": "no-parent-to-check" }
    ]
  }
}
```

### 4.6 `lilyforge build [PATH] [--entry <E>] [--profile <P>] [--output-dir <D>] [--format <F>] [--timeout <SECS>] [--dry-run] [--watch] [--trust] [--no-cache] [--instrumented] [--expressive]`

Compiles a project (or a single score, given directly) once — or, with `--watch`, repeatedly. See
`docs/BUILDS.md` for the compiler driver, the cache and the scheduler; this section is the command's
own contract, including `--watch`, `--trust`, `--no-cache`, the `build cache` subcommand (§4.6.1),
and `--instrumented`, which feeds `lilyforge grob inspect|query` (§4.10).

- `PATH` defaults to the current directory. `--lilypond` is the global flag (§2); no per-command
  flag duplicates it.
- `--entry` selects an entry point by a suffix of its path when the project has more than one;
  otherwise the project's default entry point is used, and it is an error for there to be none.
- `--profile` is one of the four built-in names (`default`, `print`, `preview`, `check`) or a name
  from the manifest's `[build.profiles]`; it defaults to the manifest's `build.default-profile`,
  or `default`.
- `--format` overrides the profile's format (and the backend it implies) with a single named
  format; it is still checked against what the resolved toolchain can actually produce.
- `--dry-run` prints the argument vector, the working directory and the environment that would be
  used, and exits without spawning anything — the command to paste into a bug report, and the one
  that exercises the command-line validation without running LilyPond.
- **`--watch`** keeps running, rebuilding through `lilybuild::watch` on every relevant change, until
  interrupted (`Ctrl-C`, `SIGINT`/`SIGTERM`). With `--json`, streams newline-delimited JSON — see
  §1's exception — one document per rebuild, in the same shape §4.6 documents below. Off by default:
  this crate never starts watching unasked.
- **`--trust`** confirms building a project you have not already marked trusted
  (`docs/SECURITY-BUILD.md` §2.2). Its absence refuses the build — in `--json` mode too — with
  exit `4` and a message naming the flag. The confirmation is remembered in your own data
  directory (`trusted-projects.json`), never in the project, so a later `lilyforge build` on the
  project at the same path does not need to repeat it.
- **`--no-cache`** skips the artifact cache entirely: this build always spawns LilyPond, and its
  result is never stored for a later build to reuse. Without it, every build — including a plain
  `lilyforge build` with no other flags — checks the cache first and stores its result on a miss;
  the response's `"cached"` field says which happened.
- **`--instrumented`** attaches `groblens`'s Scheme probe and writes a grob manifest alongside the
  score's usual artifacts, without ever touching the score's own source file. Always skips the
  artifact cache and the scheduler (an instrumented build is a diagnostic operation, not the cache's
  target workload); `clap` itself refuses `--instrumented --watch` (exit `2`, same as any other
  invalid flag combination — §4's exit-code table). The response's `"manifest"` field carries the
  written manifest's path — the `--manifest` argument `lilyforge grob inspect|query` (§4.10) take.
  Absent from the response for a plain (non-instrumented) build.
- **`--expressive`** asks LilyPond for a MIDI file that **plays what the score says**: articulation,
  slurs, ornaments, tremolos, glissandi and fermatas, rather than the flat reading it writes by
  default ([ADR-0013](adr/0013-expressive-midi.md), [MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §12). The
  IDE's interpreted playback mode, headlessly, so an expressive MIDI can be produced and exported
  without it.

  The interpretation is LilyPond's own — `ly/articulate.ly` from *this* installation, `\include`d by
  name and never copied or redistributed, plus two passes LilyForge writes for the glissando and the
  fermata, which nothing in LilyPond performs. It runs as a second, `\midi`-only score beside the
  score that prints, so **what LilyPond draws is byte-identical either way**, and the score's own
  source is never touched.

  It **unfolds every repeat**, so the MIDI is longer than the printed score. The artifacts and the
  `--json` document are a plain build's; the MIDI file is simply a different performance. The mode
  is part of the command line's fingerprint, so the two readings occupy distinct cache entries and
  neither is ever served for the other. A LilyPond without `articulate.ly` warns once, keeps the
  glissando and the fermata, and still succeeds — and so does a build whose interpretation raises,
  which performs that score exactly as written.

**Human mode**: each recognised build phase on stderr as it arrives; diagnostics grouped by file,
each with its converted 1-based line and column; the artifacts written; a summary line of counts.

**`--json`**: one document on stdout — the shape below — with progress on stderr as usual.

```jsonc
{
  "status": "succeeded-with-warnings",
  "exit-code": 0,
  "cached": false,
  "entry": "/…/score.ly",
  "profile": "default",
  "lilypond": "2.26.0",
  "diagnostics": [
    { "severity": "warning", "code": "LB0000", "message": "…", "file": "/…/score.ly", "line": 4, "column": 12 }
  ],
  "artifacts": [
    { "path": "/…/out/score.svg", "kind": "score", "format": "svg", "size": 7030 }
  ],
  "failed-files": [],
  "locale-understood": true,
  "phases": [
    { "phase": "parsing", "elapsed-ms": 3 },
    { "phase": "finished", "elapsed-ms": 41 }
  ],
  "invocation": {
    "binary": "/opt/homebrew/bin/lilypond",
    "argv": ["-dbackend=svg", "…"],
    "cwd": "/…",
    "locale": "C.UTF-8",
    "locale-confirmed": true
  }
}
```

`"manifest"` (a path string) is present only when `--instrumented` was given and LilyPond wrote a
manifest — absent from the shape above, which is a plain build's response.

Every diagnostic's code is `LB0000` — "uncatalogued"; `docs/BUILDS.md` §7 explains why `lilybuild`
keeps no catalogue of LilyPond's own messages.

**Exit codes**: `0` clean or warnings-only; `4` the score has errors (`BuildStatus::Failed`), or the
build was refused for want of `--trust`; `3` no toolchain satisfies the project's
`\version`/manifest requirement; `1` LilyForge itself failed (a `BuildError`: an unwritable output
directory, a spawn failure, an invalid profile that was not already reported through `--dry-run`);
`130` cancelled.

There is no `--explain <CODE>` flag: this command does not add one it cannot back with a catalogue.

There is also no `lilyforge build --explain-pointer <FILE:LINE:COL>`, deliberately: point-and-click
is exercised by the IDE's preview, and a test that needs it calls `lilybuild::pointclick` directly.

#### 4.6.1 `lilyforge build cache list|gc|clear`

The artifact cache (`docs/BUILDS.md` §8.2) as data — a nested subcommand of `build`, so
`lilyforge build cache list` manages the cache and a plain `lilyforge build <path>` still builds,
exactly as it always has.

- **`list`** — every entry, its size, and its last-access time, plus this **process's own**
  hit/miss counters (not a durable cross-invocation count — `lilybuild::cache::CacheStats`'s own
  documentation explains why). `--json`:
  ```jsonc
  {
    "entries": [
      { "key": "2371a3a2…", "size-bytes": 9290, "last-access-unix-ms": 1785666092167 }
    ],
    "total-bytes": 9290,
    "hits": 0,
    "misses": 0
  }
  ```
- **`gc [--max-bytes <N>] [--max-age-secs <N>]`** — evict least-recently-used entries under the
  given quota. Neither flag is required alone; giving neither removes nothing.
  ```jsonc
  { "evicted": 2, "reclaimed-bytes": 18412, "remaining": 1 }
  ```
- **`clear [--yes]`** — remove every entry. **The one command in this group that asks for
  confirmation outside `--json` mode**: it is the only one that destroys something a later build
  would otherwise have reused for free. `--yes` skips the prompt; `--json` mode requires it (there
  is no interactive prompt to answer in a script).
  ```jsonc
  { "removed": 3 }
  ```

All three exit `0` on success; `gc`/`clear`'s own I/O failures exit `1`.

### 4.7 `lilyforge convert [PATH] [--entry <E>] [--apply]`

`convert-ly` integration: upgrading a score to the LilyPond version the resolved toolchain expects.
`PATH` and `--entry` resolve exactly as in `build` (§4.6).

Without `--apply`, prints the diff and exits `0` **without writing anything** — `convert-ly` with no
flag is read-only (`docs/BUILDS.md`). With `--apply`, runs `convert-ly -e`, which edits the file in
place and leaves a `.ly~` backup; the command confirms the backup exists before reporting success.

```jsonc
{
  "file": "/…/score.ly",
  "changed": true,
  "from": "2.20.0",
  "to": "2.26.0",
  "diff": "- \\version \"2.20.0\"\n+ \\version \"2.26.0\"\n  { c4 }\n"
}
```

With `--apply`, the response carries `"backup"` instead of `"diff"`. An up-to-date file reports
`"changed": false` and no diff — exit code alone cannot distinguish "converted" from "already
current" (measured), which is why this command's JSON always says so explicitly rather than leaving
a caller to infer it.

**Exit codes**: `0` success (converted, applied, or already up to date); `4` `convert-ly` ran and
rejected the file — the user's input is unrecognisable to it, not a LilyForge defect; `3` no
LilyPond installation was found; `1` no `convert-ly` was found beside the selected installation, or
another `BuildError`.

`convert-ly` is **never invoked automatically by any other command.** `lilyforge build` reports an
unsatisfiable version requirement (exit `3`) and stops; converting is always this separate,
explicit command.

---

### 4.8 `lilyforge fmt [PATH] [--range <START>:<END>] [--check] [--write]`

The canonical, CST-based formatter (`docs/FORMATTING.md`). `PATH` is a single `.ly` file; standard
input is read when it is omitted (`--write` then refuses, since there is nothing on disk to write
back to). `--range START:END` gives byte offsets and formats only the smallest enclosing renderable
unit containing them (`lilyparse::fmt::format_range`'s own rule), printing just that region.

Without `--write`, prints the formatted result to standard output and exits `0`. `--check` prints
nothing to disk and exits `4` if the file is not already canonically formatted — the same
convention `rustfmt --check`/`gofmt -l` already establish. `--write` formats the file in place.
`--range` is not combined with `--check` or `--write`, both of which are whole-file questions.

```jsonc
{
  "path": "/…/score.ly",
  "already-formatted": false,
  "output": "{\n  c4\n  d4\n}\n"
}
```

`"output"` is omitted with `--check`/`--write`, neither of which prints the content.

**Exit codes**: `0` already formatted, or successfully printed/written; `4` (with `--check`) the
file is not canonically formatted — the user's file being non-conformant, not LilyForge failing,
fits `4`'s existing meaning exactly (§3).

### 4.9 `lilyforge check [PATH] [--filter <SEVERITY>]`

`lilyparse`'s full static-analysis pipeline (`docs/DIAGNOSTICS.md`), headlessly and **without**
invoking a real LilyPond — that is `lilyforge build`'s job; this is the fast, native alternative the
whole `LP00xx`/`LF00xx` diagnostic catalogue exists to power. `PATH` is a project root, defaulting
to the current directory. `--filter SEVERITY` (`error`, `warning`, `information`, or `hint`, the
default) reports only diagnostics at or above the given severity.

```jsonc
{
  "root": "/…/my-project",
  "diagnostics": [
    {
      "severity": "error",
      "code": "LP0007",
      "message": "unresolved reference to `notDefinedAnywhere`",
      "file": "/…/my-project/score.ly",
      "start": 75,
      "end": 94
    }
  ],
  "error-count": 1
}
```

**Exit codes**: `0` clean, or diagnostics found but none is `error`-severity (a warning alone does
not fail the command, mirroring `lilyforge build`'s own warnings-do-not-fail precedent, §4.6); `4`
at least one `error`-severity diagnostic was found; `1` LilyForge itself failed (the project could
not be opened at all).

Each file is checked against the definitions of its compilation unit: the include closure of the
first entry point that reaches it, or its own closure when none does. A file that several entry
points include is judged in the first of them only.

---

### 4.10 `lilyforge grob inspect|query`

Reads a grob manifest already produced by `lilyforge build --instrumented` (§4.6) and reports on it
through `groblens::{model,query}`. Neither subcommand invokes LilyPond or reads a project; both take
`--manifest <PATH>`, an already-produced manifest.

**The `--id`/handle format.** A `groblens::manifest::GrobId` has five fields; both subcommands
spell one as a single string, `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` — the same
`data-grob-ctx`/`data-grob-moment`/`data-grob-ordinal`/`data-grob-piece` wire values an SVG's
`data-grob-*` attributes already carry, joined with `|` and prefixed with the type. `grob query`'s
own output prints each result's handle in exactly this form, so `grob query … | grob inspect --id
<handle>` never needs a second notation. Example: `NoteHead|Voice=one/Staff/Score|1/4;0/1|0|-`.

Both subcommands additionally accept `--svg <PATH>` (repeatable, one per page, in page order) —
this build's own per-page SVG output. When given, `groblens::model::GrobTree::apply_svg_pages` and
`apply_svg_positions` correlate the real, 1-based page and the real, rendered absolute position in
from `groblens::svg::SvgIndex` before `page`/`absolute-position-*` are reported or `--page` is
applied; without it, `page` stays the manifest's own always-`0` value and
`absolute-position-points`/`absolute-position-svg-units` stay `[0.0, 0.0]` for every grob (see
below).

#### `lilyforge grob inspect --manifest <PATH> --id <HANDLE> [--svg <PATH>]...`

Every fact this crate can produce about one grob: its interfaces, its X-parent and Y-parent
(`docs/GLOSSARY.md`'s `reference point` entry — genuinely independent, never collapsed to one),
its extents, its absolute position, every fragment of its logical identity (`pieces`, for a broken
spanner), and its property snapshot classified against `groblens`'s own generated defaults.

```jsonc
{
  "id": {
    "handle": "NoteHead|Voice=one/Staff/Score|0/1;0/1|0|-",
    "kind": "NoteHead",
    "context": ["Voice=one", "Staff", "Score"],
    "moment": "0/1;0/1",
    "ordinal": 0
  },
  "interfaces": ["grob-interface", "note-head-interface", "…"],
  "x-parent": { "handle": "NoteColumn|…", "kind": "NoteColumn", "…": "…" },
  "y-parent": { "handle": "NoteColumn|…", "kind": "NoteColumn", "…": "…" },
  "page": 0,
  "system": 0,
  "extent-x": [0.0, 0.0],
  "extent-y": [0.0, 0.0],
  "absolute-position-points": [0.0, 0.0],
  "absolute-position-svg-units": [0.0, 0.0],
  "pieces": [{ "handle": "NoteHead|…", "…": "…" }],
  "properties": []
}
```

`extent-x`/`extent-y` are real arithmetic over the manifest's own recorded values — non-`[0.0, 0.0]`
for many grob types (`NoteHead`, `LyricText`, `Stem`'s own X-extent) against a manifest from the
current probe generation, and an honest `[0.0, 0.0]` for a grob type whose raw slot was still
unresolved at `after-line-breaking` (`Stem`'s Y-extent, `LyricHyphen`) — `docs/GROBLENS-PROBE.md`
§4.1 has the measurement. `absolute-position-*` is `[0.0, 0.0]` here because this example has no
`--svg`: the manifest/probe alone can never supply a real position honestly
(`docs/GROBLENS-PROBE.md` §4.2), but `--svg PATH` (repeatable, page order — the same flag `--page`
filtering needs) correlates the real, rendered position in from the build's own SVG output
(`groblens::model::GrobTree::apply_svg_positions`, §6.1). `x-parent`/`y-parent` **are** real,
resolved identities today (`docs/GROBLENS-PROBE.md` §9.2's object-tag mechanism), unaffected by
either narrowing. `properties` is empty for the same documented reason (§4.3): the probe's
property snapshot is always empty on the wire.

**Exit codes**: `0` found; `4` no grob with that handle in this manifest, or `--id` does not parse;
`1` the manifest could not be opened at all (a missing file, a header that fails to parse).

#### `lilyforge grob query --manifest <PATH> [--type <T>] [--interface <I>] [--page <P>] [--measure <N>] [--moment <M>] [--svg <PATH>]...`

The filtered query surface. `--type`/`--interface` narrow by grob type and by supported interface;
`--page` narrows by `groblens::manifest::GrobRecord::page`, which is always `0` in this generation
of the probe — real per-page assignment lives in `groblens::svg::SvgIndex`, correlated in when
`--svg` is given (see above); without it, `--page` other than `0` matches nothing, for every page.
`--measure N` (0-based) and `--moment "MAIN-NUM/MAIN-DEN;GRACE-NUM/GRACE-DEN"` narrow by musical
position (`groblens::query::in_measure`/`at_moment`) and are mutually exclusive — `--moment` wins
if both are given.

```jsonc
{
  "grobs": [
    { "handle": "NoteHead|Voice=one/Staff/Score|0/1;0/1|0|-", "kind": "NoteHead", "…": "…" }
  ],
  "count": 1
}
```

**Exit codes**: `0` (an empty `"grobs"` array is a normal, successful answer, not an error); `4`
`--moment` does not parse; `1` the manifest could not be opened at all.

---

### 4.11 `lilyforge grob why|override`

`grobtrace`'s property provenance and Override Generator, headlessly. Neither subcommand opens a
`lilyproject::Project`; both build a throwaway, single-file `lilyparse` analysis directly from
`--source`, exactly the way `grob inspect|query` build a throwaway `GrobTree` directly from
`--manifest`.

#### `lilyforge grob why --manifest <PATH> [--trace <PATH>] --source <PATH> --id <HANDLE> --property <PATH>`

Builds the property's `ProvenanceChain` and prints it: the winner (when there is a unique one),
every rejected candidate with its disposition and reason, and every evidence reference behind each.
`--property` is dot-separated (`color`, `bound-details.left.text`). `--trace` is optional — omitted,
the chain is built from the manifest's own observed value and the static candidates alone, and
`completeness` is reported `"unavailable"`; given, `--trace` must be an artifact from a
`grobtrace`-collecting build (there is no `lilyforge build --trace` flag yet; a caller drives
collection through the `grobtrace::trace::collect` API directly).

```jsonc
{
  "id": { "handle": "NoteHead|Voice=one/Staff/Score|0/1;0/1|0|-", "kind": "NoteHead", "…": "…" },
  "property": "color",
  "observed": { "kind": "symbol", "value": "red" },
  "contributions": [
    { "origin": "builtin-default", "disposition": "superseded", "reason": "…", "evidence": [] },
    { "origin": "override", "disposition": "applied", "reason": "the top of the override stack \
at this grob's context", "evidence": [{ "kind": "source", "file": "…", "start": 12, "end": 45 }] },
    { "origin": "override", "disposition": "reverted", "reason": "…", "…": "…" },
    { "origin": "revert", "disposition": "reverted", "reason": "…", "…": "…" }
  ],
  "winner": 1,
  "completeness": "complete",
  "summary": "a persistent \\override — the top of the override stack at this grob's context"
}
```

`winner` is absent (not `null` — omitted per the JSON conventions below) when no candidate is
uniquely supported: `provenance::provenance` never picks an arbitrary tie-break, and a chain with
no winner is a normal, successful answer, not an error.

**Exit codes**: `0` in every case a chain was built, including one with no winner or a partial
trace — provenance ambiguity and trace incompleteness are visible in the JSON body
(`winner`/`completeness`), not in the exit code; `4` an unparseable `--id`, an unknown grob type,
or a source that could not be parsed; `1` the manifest or trace could not be opened at all.

#### `lilyforge grob override --source <PATH> --id <HANDLE> --property <PATH> --value <VALUE> --intent <single-object|single-moment|context-remainder|context-definition> [--verify]`

Generates the smallest correct source edit for the requested intent and prints the proposal: the
selected mechanism, why it is narrower than the rejected alternatives, and a unified diff. Never
writes the source file — there is no `--apply` flag: applying an edit is the caller's act. `--value`
accepts `true`/`false`, a bare number, `'symbol`, or a quoted string. `--intent range` is not yet
reachable from the CLI (no `--range-start`/`--range-end` surface exists yet); every other intent is.
`--verify` opens `--source`'s own parent directory as a project, resolves a toolchain and entry
point, and calls `grobtrace::override_gen::verify` for real; a toolchain/project/entry point that
cannot be resolved degrades `verification` to `"unavailable"`, never a hard error. Verifying
compiles the score, so that directory must already be trusted (`lilyforge build --trust`, §4.6);
otherwise the command says so and reports `"unavailable"`. `verify` itself
reports a real `"passed"`/`"failed"`, not only `"inconclusive"`: beyond the plain compile check, it
runs two further real, instrumented, trace-collecting rebuilds (the edited overlay and the original
source as a baseline) to confirm the target property's actual post-edit value and that every
protected non-target was left alone — real evidence, not a guess, since
`groblens::manifest::GrobRecord:: properties` is always empty in this probe generation and cannot
answer this on its own. This makes `--verify` noticeably slower than a plain `override` call — three
real LilyPond builds instead of one — a deliberate, disclosed cost for a real answer.

```jsonc
{
  "id": { "handle": "NoteHead|Voice=one/Staff/Score|0/1;0/1|0|-", "kind": "NoteHead", "…": "…" },
  "property": "color",
  "form": "tweak",
  "rationale": "a \\tweak reaches only the one clicked music event — narrower than …",
  "diff": "--- a/source\n+++ b/source\n@@ -1,3 +1,3 @@\n …",
  "protected-non-targets": [],
  "verification": "not-run"
}
```

**Exit codes**: `0` a proposal was generated (whether or not it was verified); `4` an unparseable
`--id`/`--value`, an unknown/mistyped property, no safe insertion context could be identified, or
the source revision is stale; `1` the source could not be read at all.

---

### 4.12 `lilyforge grob collisions|spacing|explain|eval|diff`

The analysis surface, built on `grobtrace::{collision,spacing,explain,scheme,diff}`. Like
`grob why|override`, none of these open a `lilyproject::Project`.

**A geometry caveat that applies to every one of these commands except `eval`.** Extent is real for
many grob types today (`NoteHead`, `LyricText`, `Stem`'s own X-extent — `docs/GROBLENS-PROBE.md`
§4.1, `\`grob inspect\``'s own §4.10 entry states the identical fact). Absolute position is real
too, but only for a grob this build's own rendered SVG output has correlated in
(`groblens::model::GrobTree::apply_svg_positions` — `docs/GROBLENS-PROBE.md` §4.2/§6.1/§6.2): `grob
collisions` and `grob explain` (which runs collision analysis internally) both take a `--svg` flag
for exactly this, mirroring `grob inspect`/`grob query`'s own `--svg`. **Without `--svg`, `grob
collisions`/`grob explain` always report zero findings** — not because nothing collides, but because
`grobtrace::collision::candidate::candidates_for_page` only ever considers a grob with a real,
correlated position and refuses to fabricate a shared origin for one that has none. With `--svg`, a
finding whose participants both resolved a real extent is reported as fully `"completeness":
"complete"`; one where either side's extent is still an unresolved placeholder is `"partial"`. `grob
spacing`'s horizontal half and `grob diff`'s movement/extent detection do not use this same strict
correlation yet — they still compose a real extent shape against the older, always-zero position
fallback (`docs/GROBTRACE.md` §6.2 records this as the remaining follow-up) and so still report
`"completeness": "partial"` unconditionally, regardless of `--svg`/`--trace`. `grob spacing
--breaks`/`--pages` is the one command whose core data (line-break permission/penalty and the
*selected* line break) does not depend on position at all: those come from `NonMusicalPaperColumn`'s
own grob properties, reached through `--trace`, and are real regardless of the offset gap — see that
subcommand's own entry.

#### `lilyforge grob collisions --manifest <PATH> [--page <N>] [--proximity <STAFF-SPACES>] [--svg <PATH>]...`

Skyline-based collision, contact and proximity findings. `--proximity` (default `0.5`) sets the
positive-clearance threshold below which a non-touching pair is still reported as a `"proximity"`
finding rather than dropped. `--svg` (one flag per page, in page order — this build's own rendered
SVG output) correlates each grob's real absolute position in before candidates are found; **omitting
it means every grob has no correlated position and the command always reports zero findings**, per
the geometry caveat above.

```jsonc
{
  "count": 1,
  "findings": [
    {
      "participants": [{ "handle": "NoteHead|…", "…": "…" }, { "handle": "Stem|…", "…": "…" }],
      "contact": "collision",
      "kind": "NoteStem",
      "penetration": -0.184,
      "interval": [12.0, 12.5],
      "severity": "medium",
      "evidence": [{ "kind": "geometry", "grob": { "…": "…" }, "field": "extent" }],
      "completeness": "complete"
    }
  ]
}
```

**Exit codes**: `0` every finding is `"complete"`; `6` the analysis as a whole (or any one finding)
is not `"complete"` — see the geometry caveat above; `1` the manifest could not be opened.

#### `lilyforge grob spacing --manifest <PATH> [--trace <PATH>] [--system <N>] [--breaks] [--pages]`

Horizontal column spacing by default; `--breaks`/`--pages` switch to line/page-break candidacy
instead. `--trace` should come from a build collecting
`grobtrace::spacing::collect::break_property_filter`; without it, `--breaks`/`--pages` still list
every candidate column but every `permission`/`penalty` is absent.

A line break's `selected` is real (derived from `groblens::manifest::GrobRecord::system`, a
populated field). A page break's `selected` is always absent —
`groblens::manifest::GrobRecord::page` is a placeholder in every generation of the probe so far;
`docs/GROBTRACE.md`'s spacing section names the exact gap. Neither scope ever reports a
spring/rod ideal distance or a page-breaking candidate cost — those are internal to LilyPond's
spacing/breaking engine and are not observable through any grob property.

```jsonc
{
  "scope": "line",
  "candidates": [
    { "column": { "handle": "NonMusicalPaperColumn|…", "…": "…" }, "permission": "allow",
      "penalty": 0.0, "selected": true }
  ],
  "completeness": "partial"
}
```

**Exit codes**: `0` complete; `6` partial/unsupported/unavailable (the common case without
`--trace`, or always for `--pages`' own `selected`); `1` the manifest/trace could not be opened.

#### `lilyforge grob explain --manifest <PATH> [--trace <PATH>] [--proximity <STAFF-SPACES>] [--svg <PATH>]...`

Runs collision analysis (as `grob collisions` does, at the given `--proximity` and `--svg`) and the
explanation rule catalogue (`docs/EXPLANATIONS.md`) over the result: typed claims, each with
non-empty evidence; conditional remedies, ranked by risk; and a rendered narrative. `--trace` is
accepted for forward compatibility (spacing/break-derived claims are not yet composed into this
command — `docs/GROBTRACE.md` records the gap) but not yet consumed. `--svg` has the identical
requirement `grob collisions` documents above — without it, the collision analysis this command runs
internally always finds nothing to explain.

```jsonc
{
  "claims": [
    { "rule-id": "collision.penetration", "subject": "Pair(NoteHead, Stem)",
      "predicate": "collides-with", "object": "Number(-0.184)", "evidence": ["…"] }
  ],
  "remedies": [
    { "condition": "…", "action": "…", "risk": "low", "documentation": "https://lilypond.org/…" }
  ],
  "completeness": "complete",
  "narrative": "…"
}
```

**Exit codes**: `0` complete; `6` the underlying collision analysis is not complete; `1` the
manifest/trace could not be opened.

#### `lilyforge grob eval --source <PATH> (--expr <SCHEME> | --expr-file <PATH>) [--timeout <SECS>] --trust`

Evaluates one Scheme expression in a **dedicated** LilyPond process, spawned fresh for this one
request — never the user's own build (`docs/SCHEME-DEBUGGER.md` has the full security framing).
`--expr` and `--expr-file` are mutually exclusive; one is required. `--trust` is mandatory — there
is no environment variable, config default, or TTY heuristic that supplies it silently, matching
`lilyforge build --trust`'s own rule (§4.6). `--timeout` defaults to `10` seconds; the dedicated
process's entire tree is confirmed gone before the command returns, whether it finished, failed, or
timed out.

```jsonc
{
  "value": "Integer(3)",
  "stdout": "",
  "stderr": "…",
  "duration-ms": 190,
  "completeness": "complete"
}
```

`value` is the evaluated `grobtrace::scheme::SchemeValue`'s debug representation — a stable enough
shape for a human or a script matching loosely, not a committed wire format of its own; a caller
needing typed values should use the `grobtrace` API directly. `value` is absent when evaluation did
not reach a result (a compile error, a timeout, a cancellation) — `completeness`/`stderr` carry the
reason.

**Exit codes**: `7` `--trust` was not passed; `8` the dedicated process was killed at the timeout;
`6` some other reason evaluation did not reach a result (a LilyPond-side failure — see `stderr`);
`0` a value was obtained; `3` no LilyPond toolchain is available.

#### `lilyforge grob diff --before <MANIFEST> --after <MANIFEST> [--tolerance <STAFF-SPACES>] [--ignore-type <TYPE>]... [--reflow-is-failure]`

Tiered, evidence-bearing grob matching between two manifests: exact id, then logical id (ignoring
broken piece), then type+context+moment, then type+context alone — an ambiguous candidate is never
guessed into a pairing. `--tolerance` (default `0.01` staff spaces) is the movement/extent-change
threshold; `--ignore-type` (repeatable) excludes a grob type from the policy judgement without
hiding it from the raw change list; `--reflow-is-failure` treats any line/page-break change as a
policy violation on its own. Refuses (exit `1`) rather than compare when the two manifests recorded
a different staff size — every other difference (page count, missing header) is reported as
`"completeness": "partial"` instead.

```jsonc
{
  "changes": [
    { "before": { "…": "…" }, "after": { "…": "…" }, "tier": "exact", "kind": "Moved(Delta2 { dx: 0.0, dy: 2.1 })" }
  ],
  "changed-pages": 1,
  "policy-passed": false,
  "violations": 1,
  "completeness": "complete"
}
```

**Exit codes**: `5` one or more changes violated the policy; `0` every change satisfied it (or
there were none); `6` the diff completed but is not `"complete"` (a missing staff-size header on
one side); `1` a manifest could not be opened, or the two manifests recorded different staff sizes.

### 4.13 `lilyforge search PATTERN [PATH] [--regex] [--case-sensitive] [--replace <TEXT>] [--apply]` / `lilyforge search --undo [PATH]`

The headless equivalent of the IDE's workspace search/replace: regex or literal search across every
file `PATH`'s project index scans (`FileRole::Score`/`Included`/ `Standalone` — the same set `check`
scans), with an optional apply-and-undo replace. `PATTERN [PATH]`, in that order, mirrors
`ripgrep`'s own well-known `rg PATTERN [PATH]` shape rather than this crate's usual `PATH`
positional plus flags.

- Plain `lilyforge search foo` searches literally, case-insensitively (the IDE's own default).
  `--regex` treats `PATTERN` as `regex`-crate syntax; `--case-sensitive` disables the
  case-insensitive default.
- `--replace TEXT` alone **previews** what would change — `files-changed` lists every file with a
  match, `applied` is `false`, and nothing is written. Add `--apply` to actually write it.
  `--apply` without `--replace` is a usage error.
- **`--apply` writes a `<file>~` backup** alongside every changed file, holding its exact
  pre-replace bytes — the same convention `lilyforge convert --apply`'s own `convert-ly -e` backup
  already uses, not a session-state JSON file (this process has no session to keep one in between
  invocations). `lilyforge search --undo [PATH]` restores every `<file>~` backup found under
  `PATH` and removes it.

```jsonc
{
  "root": "/…/orchestral-piece",
  "pattern": "ritardando",
  "regex": false,
  "case-sensitive": false,
  "matches": [
    { "file": "/…/score.ly", "line": 42, "column": 5, "line-text": "  ritardando molto" }
  ],
  "truncated": false,
  "files-changed": ["/…/score.ly"],
  "applied": true
}
```

`lilyforge search --undo`'s document is `{ "root": "…", "files-restored": ["…"] }`.

---

### 4.14 `lilyforge target list [PATH] [--profile <P>]`

Every **build target** this project offers: an entry point, a profile, and the output role the
manifest declares for it.

An entry point is a file that can be compiled; a target is a thing you ask for. `project entries`
answers the first question, this answers the second — and it prints the same target ids the IDE
persists and `lilyforge build --target` accepts, which is what makes the two surfaces name the same
objects rather than merely describe similar ones.

```console
$ lilyforge target list fixtures/projects/manifest-full
Targets
* Full score   score.ly::draft
  entry         score.ly
  profile       draft
  origin        declared
  role          score
  Violin part  parts/violin.ly::draft
  entry         parts/violin.ly
  profile       draft
  origin        declared
  role          part

Profiles: default, print, preview, check, draft (default: draft)
```

```jsonc
{
  "root": "…",
  "profiles": ["default", "print", "preview", "check", "draft"],
  "default-profile": "draft",        // the manifest's own `build.default-profile`
  "default-target": "score.ly::draft",
  "targets": [
    { "id": "parts/violin.ly::draft", "entry": "parts/violin.ly", "profile": "draft",
      "name": "Violin part", "origin": "declared", "role": "part",
      "is-default": false, "available": true, "unavailable": [] }
  ]
}
```

A target that cannot be built is listed with `available: false` and the reason — a profile that does
not exist, an entry point that is gone, an `\include` that does not resolve. **Explained, never
omitted**: a target that silently vanished would look like a bug in the project.

A project with no entry point at all — a library of `.ily` files — has an empty list and exits `0`.
That is the true answer, not a failure.

---

### 4.15 `lilyforge catalog search|grob|property|interface|context`

The version-matched grob, interface, context and property database, askable.

**No LilyPond is executed.** The database was extracted from a real installation by
`cargo xtask gen-builtins` and is embedded in `lilyparse`; this reads it. It therefore answers on a
machine with no LilyPond at all, which matters because it is the surface that tells you what to
install one *for*.

Every answer states which release it describes, and whether that is the release asked for:
`--version` if given, else the installation this machine would build with, else the newest embedded
database. An approximation is visible (`exact-version: false`), never silent.

```console
$ lilyforge catalog property thickness
LilyPond 2.26.0
property thickness
  type              number?
```

```jsonc
{ "version": "2.26.0", "exact-version": true, "kind": "property",
  "name": "thickness", "found": true, "type-predicate": "number?",
  "description": "…", "interfaces": ["…"], "grobs": ["…"] }
```

`catalog grob NAME` adds `class`, `defaults` (each with `is-callback`, because a default computed at
engrave time is not a value you can copy back into your source) and `accepts` — the property names
`\override` will take, which is the interface closure and not merely the grob's own defaults.

`catalog search [TEXT] [--kind K] [--grob G] [--limit N]` ranks exact names first, then prefix, then
substring, then description. Exits `9` when nothing matches; a name no release defines exits `9`
too.

---

### 4.16 `lilyforge artifact list|export|clean`

A project's build output.

**What a one-shot process can honestly say.** The IDE's Artifact Manager lists artifacts from its
session's build history, so every row carries the target, profile and LilyPond that produced it. A
CLI invocation has no session. So this reports the *files* in the project's output directory —
name, format, size, modification time — and says so. `lilyforge build --json` is where a script gets
real provenance: its outcome names exactly the artifacts that build produced.

```jsonc
{ "output-dir": "…/out", "total": 3,
  "files": [ { "name": "score.svg", "format": "svg", "size": 40960,
               "modified-unix-ms": 1785000000000 } ] }
```

`artifact export <FILE> <DESTINATION> [--path <PATH>]` copies one output file somewhere else. It
never touches the build cache; a file that is not there exits `9`.

`artifact clean [PATH] [--format F] [--yes]` removes derived output. **Without `--yes` it removes
nothing** and prints exactly what it would remove, which is also what a script should run first.
Bounded to the project's declared `build.output-dir` and to plain files inside it.

---

### 4.17 `lilyforge docs status|search|show|section`

The installed LilyPond manuals, and LilyForge's own, askable.

**No LilyPond is executed.** The manuals are files; this reads them. A toolchain is needed only to
know *where* to look — with `--root` naming a documentation tree directly, this answers on a machine
with no LilyPond at all, which is the machine of a user who has unpacked the manuals in order to
learn what to install one for.

**Most installations ship no manuals.** The Homebrew LilyPond ships none, and the official binary
tarball is minimal by its build scripts' own description. That is exit `9` with the paths that were
looked at and what to do about it — not an error and not silence.

```console
$ lilyforge docs status
Documentation for LilyPond 2.26.0
  HTML   /usr/local/share/doc/lilypond/html
         matches this LilyPond — found via the data tree's prefix
  Info   /usr/local/share/info
         does not state which release it documents — found via the data tree's prefix
  1349 sections, 3913 index terms, restored from cache
```

Every answer states the release the documentation describes and whether it is the toolchain's own:
`matches-toolchain` in JSON, so a script does not parse the sentence. Documentation for another
release is labelled, never silently used.

`docs show SYMBOL` resolves a command or index term through the map the manuals' own authors wrote —
928 `\command` entries in the Notation Reference alone — and lists every place it is indexed rather
than guessing one:

```console
$ lilyforge docs show '\fixed'
  learning        3.4.3 Absolute note names
                  learning/absolute-note-names.html#absolute-note-names
  notation        1.1.1 Absolute octave entry
                  notation/writing-pitches.html#absolute-octave-entry
```

`docs search TEXT [--manual M] [--limit N]` ranks an index term above a title above the body text,
and every hit carries a `snippet` and a `matched` saying which of the three it was. A `link` is
`page.html#anchor` relative to the manuals directory — one entry per *section*, so it addresses the
subsection and not merely the page it lives in.

```jsonc
{ "toolchain-version": "2.26.0", "documentation-version": "2.26.0", "total": 24,
  "hits": [ { "manual": "learning", "title": "3.2.5 Single-staff polyphony",
              "link": "learning/single_002dstaff-polyphony.html#single_002dstaff-polyphony",
              "matched": "text", "term": null, "snippet": "Polyphonic music in LilyPond, …" } ] }
```

Nothing matching exits `9`. See [DOCUMENTATION-SERVICE.md](DOCUMENTATION-SERVICE.md) for what is
indexed and what is deliberately not.

`docs section LINK` opens one section by a hit's `link` and shows what the IDE's browser offers
beside it: every verbatim example, exactly as the manual prints it, and each Internals Reference
link with the catalogue kinds that hold that exact name for the release the manual describes. The
JSON document is the bridge's own `docs/section` answer, so the two cannot disagree. Measured on the
real 2.26.0 manuals:

```console
$ lilyforge docs section notation/accidentals.html
1.1.3 Accidentals
  notation/writing-pitches.html#accidentals
  example 1
    \relative c'' { ais1 aes aisis aeses }
  …
  Accidental_engraver           not in the catalogue
  Accidental                    grob
  AccidentalCautionary          grob
  accidental-interface          interface
```

`accidentals.html` is a redirect stub; the section it names is the one shown. A page the index does
not cover — an Internals Reference page itself — exits `9`.

`--manual lilyforge` on `search` and `section` answers from **LilyForge's own manual**, which is
embedded in the binary: no installation is looked for, `documentation-version` is `null`, and every
hit's `corpus` is `lilyforge` with a `link` relative to that manual. A search naming no manual
stays with LilyPond's, so exit `9` keeps meaning that this machine has none.

---

### 4.18 `lilyforge snippet list|render|validate|import|export`

The headless surface for the same versioned registry used by Snippet Manager and Quick Insert.
`list` searches effective definitions by text, tag, mode, scope or LilyPond version;
`--include-disabled` includes disabled winners and `--all-definitions` also exposes shadowed
sources. `render ID --value INDEX=TEXT` returns exact insertion text and tab order.

`validate FILE` performs no write. `import FILE --scope user|workspace|project` is atomic and
requires `--replace` before overwriting an existing id; title conflicts with other ids still fail.
`export FILE --scope ... [--id ID]...` writes either the whole editable scope or a selected subset.
Workspace and project stores default to the current directory and can be named independently with
`--workspace PATH` and `--project PATH`. See [SNIPPETS.md](SNIPPETS.md) for the format and paths.

### 4.19 `lilyforge transform list|<OPERATION> PATH [--at LINE:COL[-LINE:COL] | --range START:END] [--entry PATH] [--project DIR] [--write]`

Headless parity for every semantic transformation of [TRANSFORMATIONS.md](TRANSFORMATIONS.md).
`list` names the seventeen operations and their parameters (the Rust catalogue the IDE's dialog is
built from). Every other subcommand plans one operation over `PATH`:

| Subcommand | Parameters |
|---|---|
| `transpose` | `--from PITCH --to PITCH` |
| `transpose-interval` | `--interval M3` (a leading `-` is accepted) |
| `to-absolute`, `make-durations-explicit`, `remove-redundant-durations`, `unwrap-tuplet`, `join-tied-notes`, `split-dotted-notes` | none |
| `to-relative` | `[--reference PITCH]` |
| `change-language` | `--language NAME` |
| `respell` | `--policy sharps\|flats\|simplest` |
| `scale-durations` | `--factor 1/2` |
| `wrap-tuplet` | `--ratio 3/2 [--form tuplet\|times]` |
| `extract-variable` | `--name NAME` |
| `inline-variable` | `[--remove-definition]` |
| `move-definition` | `--include PATH` |
| `wrap` | exactly one of `--relative [PITCH]`, `--transpose FROM TO`, `--repeat KIND COUNT`, `--tag NAME`, `--voice [NAME]`, `--context TYPE [--name NAME]` |

The selection is `--at` in 1-based lines and character columns, a cursor when it is one position,
or `--range` in bytes; neither means the start of the file. Durations, note-name languages and the
LilyPond release depend on what is read before a file, so `PATH` is planned in its compilation
unit: the one `--entry` starts, or else the first entry point of the project whose includes reach
`PATH`, or else `PATH` alone. The project is found as the IDE would have it open:

1. `--project DIR` when given;
2. else, with `--entry`, the nearest directory at or above the entry holding a `lilyforge.toml`,
   else the entry's directory;
3. else the nearest directory at or above `PATH` holding a `lilyforge.toml` — so
   `lilyforge transform … project/parts/violin.ily` plans in `project/` and finds `project/main.ly`;
4. else, in a folder without a manifest, the nearest of `PATH`'s directory and its ancestors with a
   `.ly` file directly inside it whose includes reach `PATH` — searching at most four levels up,
   and never past a directory holding `.git`, `.hg`, `.svn` or `.lilyforge`, the home directory or
   the filesystem root — else `PATH`'s own directory.

Includes are resolved beside the including file, then beside the entry. The release is the entry's
`\version`, else the default LilyPond installation's version, else the newest embedded release —
the policy the IDE and the language server share ([TRANSFORMATIONS.md](TRANSFORMATIONS.md) §7.1);
the command prints which, and says so when the embedded database only approximates it. Files
outside the project directory are never edited.

Without `--write` nothing is written: the command prints the title, the release, the summary, the
assumptions, the verification state and the unified diff. With `--write`, unless verification
failed (exit `11`, nothing written), the changed files are written as one set
(TRANSFORMATIONS.md §7.4): every file's base is verified, a created file must still be absent, and
every other document the plan read must still be as it was read (§7.2) — checked before staging
and again immediately before the renames — else nothing is written and the command exits `10`;
all contents are staged, then renamed into place, and if staging or a rename fails, the files
already replaced are restored and the command exits `1`, saying whether every file is as it was or
naming the ones that could not be restored. The set is not crash-atomic, and a writer changing a
file between the final check and its rename is not detected. A refusal to plan exits `10` with its
reason.

```sh
lilyforge transform transpose-interval score.ly --at 12:5-12:30 --interval M2
lilyforge transform to-absolute parts/violin.ily --at 3:10 --entry score.ly --write
lilyforge --json transform move-definition score.ly --at 2:1 --include parts/violin.ily
```

With `--json` a plan is `{ "operation", "title", "summary", "assumptions", "verification": { "state",
… }, "changes": [{ "path", "created", "edits" }], "diff", "written", "database", "write-refusal"?,
"write-failure"? }` and a refusal is `{ "refused": true, "database", "kind", "code", "message",
"range" }`. `database` is `{ "version", "requested"?, "source": "entry-directive" | "toolchain" |
"newest-embedded", "exact", "entry" }`; `write-failure` is `{ "path", "message", "restored",
"unrestored": [] }`.

### 4.20 `lilyforge midi inspect FILE`

A MIDI file as proofreading playback reads it ([MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §3): the same
limits, tempo map and track facts the IDE's transport uses. Prints the format and division, the
duration, the events kept and skipped, every tempo and meter segment, and each track with its name,
instrument, channels and note count.

**Exit codes**: `0` read; `4` the file is not one playback reads — damaged, format 2, SMPTE
division, or past a limit — with the reason; `9` the file does not exist.

With `--json`: `{ "path", "format": "single-track" | "multi-track", "ppq", "duration-micros",
"end-tick", "events", "skipped-events", "tracks": [{ "index", "name", "instrument", "channels",
"notes" }], "tempo": [{ "tick", "micros", "micros-per-quarter", "quarter-notes-per-minute" }],
"meter": [{ "tick", "bar", "numerator", "denominator" }] }`. `channels` is a bit set, bit `n`
channel `n + 1`.

### 4.21 `lilyforge playback devices` / `lilyforge playback play FILE [--backend synthesizer|midi-port] [--device ID] [--soundfont PATH] [--from SECONDS] [--until SECONDS] [--speed PERCENT] [--volume DB] [--mute TRACK]… [--solo TRACK]…`

The playback backends, headlessly, through the same `lilyplay` session the IDE opens — which makes
`playback play` the per-platform qualification of the audio and MIDI-port outputs
([ADR-0012](adr/0012-midi-proofreading-playback.md)).

`devices` lists audio devices (the synthesizer's outputs) and MIDI output ports, marking each
platform default with `*`; a backend that could not be asked says why instead of printing an empty
list.

`play` opens the output, applies mute, solo, speed and volume (`--volume`, −30 to +12 dB, the
synthesizer only), seeks to `--from`, and plays until the file
ends, `--until` is reached, the device is lost, or Ctrl-C. Progress goes to standard error once a
second. `--soundfont` renders with a SoundFont 2 file; one that cannot be loaded is reported and the
proofreading voice plays instead. Track indices are the ones `midi inspect` prints.

**Exit codes**: `0` played to the end or to `--until`; `4` the file is not one playback reads; `9`
the file does not exist; `12` there was no output to play through, the one named is absent, the
platform refused it, or it was lost while playing; `130` cancelled.

With `--json`, `devices` emits `{ "audio": Availability, "ports": Availability }`, each
`{ "status": "listed", "devices": [{ "id", "name", "backend", "is-default" }] }`,
`{ "status": "not-built" }` or `{ "status": "failed", "reason" }`; `play` emits, once it stops,
`{ "path", "output": { "backend", "device-id", "device-name", "voice", "sample-rate"? }, "from-micros",
"stopped-at-micros", "reason": "ended" | "until" | "cancelled" | "device-lost", "late-blocks",
"closed-cleanly" }`.

```sh
lilyforge playback devices
lilyforge playback play build/score.midi --from 30 --until 45 --speed 75 --solo 2
```

---

## 5. JSON conventions

- **`kebab-case` field names**, matching how `serde` spells enum variants across the ecosystem.
- **No `null` where absence is meaningful.** An optional field is omitted, so `has("guile-version")`
  distinguishes "not reported" from "reported as nothing".
- **Paths are absolute strings**, in the platform's own spelling as `VfsPath` normalises them.
- **Versions are strings**: `"2.26.0"`, not a three-field object.
- **A list is always present**, possibly empty. A consumer should not have to check whether
  `rejected` exists before reading it.

The shapes are declared as `serde` types in `apps/lilyforge-cli/src/json.rs`, never as `json!`
literals, so that the compiler checks them, the tests parse the output back into them, and
`lilybridge` re-uses them as wire DTOs, where the shapes agree, rather than defining them a second
time.

---

## 6. Related documents

- [TOOLCHAIN.md](TOOLCHAIN.md) — what the `toolchain` group is doing underneath.
- [fixtures/README.md](../fixtures/README.md) — the corpus the `fixtures` group operates on.
- [ARCHITECTURE.md](ARCHITECTURE.md) §3.13 — why this binary exists.
- [adr/0004-logic-in-rust.md](adr/0004-logic-in-rust.md) — the decision it enforces.
- [CONVENTIONS.md](CONVENTIONS.md) §4 — the `print_stdout` carve-out this crate takes.
- [EXPLANATIONS.md](EXPLANATIONS.md) — the rule catalogue `grob explain` (§4.12) renders.
- [SCHEME-DEBUGGER.md](SCHEME-DEBUGGER.md) — the security framing `grob eval` (§4.12) operates
  under.
- [GROBTRACE.md](GROBTRACE.md) — the trace/probe basis `grob spacing`'s `--breaks`/`--pages` and
  `grob collisions`/`diff`'s geometry caveat both depend on.
