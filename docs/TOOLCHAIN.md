# Toolchain discovery

> **Purpose**: how LilyForge finds LilyPond, what it asks it, what it caches, and what to do when it
> does not find yours.
> **Audience**: users whose LilyPond is not detected, and engineers working on `lilytool`.

The component is [`crates/lilytool`](../crates/lilytool/); this document explains it, the code
defines it.

**LilyForge never installs, downloads or bundles LilyPond** ([NON-GOALS.md](NON-GOALS.md)). It finds
the one you have, asks it what it can do, and adapts. If you have none, it says so and tells you how
to get one.

---

## 1. The precedence order

Four layers, searched in this order. Every discovered installation records **which layer found it**,
because "why did it pick that one?" has to be answerable without a debugger.

| # | Layer | What it is |
|---|---|---|
| 1 | **Explicit** | A path the caller supplied: `lilyforge --lilypond <path>`, a project manifest, an IDE setting |
| 2 | **Environment** | `LILYFORGE_LILYPOND` |
| 3 | **`PATH`** | The first `lilypond` on `PATH` — what most people mean by "the LilyPond I installed" |
| 4 | **Platform location** | The conventional places listed in §2 |

Within one version, the highest-precedence layer wins. Across versions, **the newest wins**: a 2.26
found in a platform location is preferred to a 2.24 on `PATH`. `lilyforge toolchain list` marks the
default with `*`.

An explicit path may name the executable, its directory, or an installation prefix: `/opt/lilypond`,
`/opt/lilypond/bin` and `/opt/lilypond/bin/lilypond` all work.

### 1.1 Turning layers off

`lilyforge --lilypond <path>` searches **only** that path. A user who has said which LilyPond to use
does not want a list of the others, and probing them would be work they did not ask for.

### 1.2 A path a user named that is not there

Layers 1 and 2 are the two a *person* points at LilyPond with. A path either of them names that
resolves to no executable is reported as an **unresolved binding** — `path`, the layer, and
`lilytool`'s own refusal reason — in `DiscoveryReport::unresolved`, `ToolchainRegistry::unresolved`,
`lilyforge toolchain list --json` and the IDE's Toolchain Manager.

Layer fall-through still happens: the lower layers are still searched, and a usable installation
found there is still used — but **the fallback is visibly a fallback**. A `LILYFORGE_LILYPOND`
naming a moved or mistyped path never becomes a candidate, and `rejected` only holds candidates that
were probed and refused; without the unresolved-binding report, `toolchain check` would report
`usable: true`, hand back a *different* binary, and exit `0`, and a CI job, or a user whose pinned
installation moved, would get builds from a LilyPond they had not asked for, attributed to the one
they had. That is what happened before this report existed.

Only layers 1 and 2 report this way. A `PATH` entry or a platform location with no `lilypond` in it
is not a binding anybody expressed, and listing every one of them as "refused" would bury the two
that mean something.

---

## 2. The platform locations

Probed, never assumed: each is a `stat`, and a path that is not there costs nothing. Every entry
here is a documented default of a real distribution channel — a location that is not is a location
that costs everybody a syscall and finds nobody a LilyPond.

**macOS**

| Path | Source |
|---|---|
| `/opt/homebrew/bin` | Homebrew's default prefix on Apple Silicon |
| `/usr/local/bin` | Homebrew's default prefix on Intel |
| `/Applications/LilyPond.app/Contents/Resources/bin` | The official macOS bundle from lilypond.org |
| `/opt/local/bin` | MacPorts' default prefix |

**Linux and other Unix**

| Path | Source |
|---|---|
| `/usr/bin` | Distribution packages, per the Filesystem Hierarchy Standard |
| `/usr/local/bin` | Locally installed programs, per the same |
| `/var/lib/flatpak/exports/bin` | Flatpak's system-wide exports |
| `/run/current-system/sw/bin` | NixOS' current system profile |
| `~/.local/bin` | The per-user location `pip --user` and friends install into |
| `~/.local/share/flatpak/exports/bin` | Flatpak's per-user exports |
| `~/.nix-profile/bin` | Nix's per-user profile |

**Windows**

| Path | Source |
|---|---|
| `%ProgramFiles%\LilyPond\usr\bin` | The official installer, per machine |
| `%LOCALAPPDATA%\Programs\LilyPond\usr\bin` | The official installer, per user |

The per-user Unix entries appear only when `HOME` is set; the Windows entries only when the
corresponding variable is.

### 2.1 The environment variables LilyForge reads

Exactly these, and nothing else:

`LILYFORGE_LILYPOND` · `PATH` · `HOME` · `USERPROFILE` · `ProgramFiles` · `LOCALAPPDATA`

A test asserts the list, so a variable added in code and not here is a variable nobody knows is
read.

---

## 3. The two identification channels

LilyPond will tell you its version two ways, and they are not equally trustworthy.

### 3.1 The Scheme channel — preferred

```bash
lilypond -e '(begin (display (ly:version)) (newline) (display (ly:get-option (quote datadir))) (newline) (display (version)) (newline))'
```

```text
(2 26 0)
/opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0
3.0.11
```

A Scheme datum from the program's own accessor. Not translated, not reformatted between releases,
not decorated. One invocation yields the LilyPond version, the data tree **and** the exact Guile
version — `3.0.11`, where the human banner says only `3.0`.

### 3.2 The `--version` banner — fallback

```text
GNU LilyPond 2.26.0 (running Guile 3.0)
```

and, on an Italian machine,

```text
GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)
```

The numbers survive translation; the words around them do not. LilyForge parses it by looking for
the tokens `LilyPond` and `Guile`, which are proper nouns and are not translated. It is still
parsing prose, which is why it is the fallback.

Which channel answered is recorded on every toolchain and shown by `lilyforge toolchain info`. A
support report that says "we read this from the translated banner" is a different report from one
that says "we asked the program".

### 3.3 Two spawns, not five

`lilypond -dhelp -e '<probe>'` runs the probe expression **and** prints the option listing, in that
order, exiting `0`. Verified on 2.24.4 and 2.26.0. So identification costs two process spawns rather
than the five a naive implementation would take:

| Spawn | What it gets |
|---|---|
| `lilypond -dhelp -e '<probe>'` | version, data tree, Guile version, every `-d` option and its default, the backend list |
| `lilypond --help` | the values `--formats` accepts |

The probe's output is delimited by sentinels, so its position within the combined output does not
matter.

---

## 4. The capability probe

**There is no version-number lookup table anywhere in `lilytool`, and there must never be one.** Not
`if version >= 2.26 { supports_cairo = true }`, not a `match` on a minor number, nothing.

A table is a claim about a program we have not seen. A probe is a measurement of the one in front of
us. The two differ exactly when it matters: a release that postdates this LilyForge, a distribution
build with options compiled out, the user's own build from source.

| Question | Source | Localised? |
|---|---|---|
| Which `-d` options exist, and their defaults | `lilypond -dhelp` | Names and defaults: no. Descriptions: not in 2.24 or 2.26 |
| Which backends exist | the `backend` option's description | as above |
| Which `--formats` values exist | `lilypond --help` | Descriptions: **yes**. Option spellings: no |

Only the parts that are not localised are parsed: option names, Scheme symbol literals and
long-option spellings. Never prose.

### 4.1 What the difference looks like

Feeding `lilytool` captured output from two releases produces two different capability sets, which
is asserted by a test:

| | 2.24.4 | 2.26.0 |
|---|---|---|
| Options listed | 51 | 54 |
| Backends | `ps`, `svg` | `ps`, `cairo`, `svg` |
| Only in 2.24 | `svg-woff` | — |
| Only in 2.26 | — | `first`, `last`, `read-file-list`, `staff-size` |
| Guile | 2.2 | 3.0 |

### 4.2 The options LilyForge itself needs

`clip-systems` · `crop` · `debug-skylines` · `embed-source-code` · `include-settings` · `job-count`
· `point-and-click` · `preview` · `separate-log-files`

This is **not** a version table: it is the list of options *this codebase* uses, and whether each is
present is always answered by the probe. `lilyforge toolchain info` reports any that are missing by
name, and a gated test fails loudly if the installed LilyPond lacks one — discovering that here is
much cheaper than discovering it in `groblens`.

The **SVG backend** is required by [ADR-0007](adr/0007-svg-primary-backend.md): it is the inspection
substrate the whole ecosystem is built on.

---

## 5. The data tree

`(ly:get-option 'datadir)` gives the tree, and LilyForge verifies that it exists and contains `scm`
and `ly` before accepting the installation. Those two are checked by name because they are what the
rest of the ecosystem reads: `lilyparse`'s builtin database is extracted from
`scm/lily/define-grobs.scm`, and `groblens` writes its probe against the modules beside it. A data
tree without them is not usable, and saying so at discovery is better than a confusing failure three
phases later.

### Which release each embedded database was extracted from

`cargo xtask gen-builtins` runs its probe inside one real installation and writes
`crates/lilyparse/data/<version>.postcard` beside a `.provenance.toml` recording the binary it read
and the size of every extracted table. Both committed databases are **extractions**, not
migrations:

| Release | Extracted from | Note |
|---|---|---|
| 2.24.4 | `/opt/lilypond-2.24.4/bin/lilypond` | Guile 2.2; the probe strips that Guile's docstring arglist header |
| 2.26.0 | `/opt/homebrew/bin/lilypond` | Guile 3.0 |

Both were regenerated when the output-definition variables, header fields and closed vocabularies
were added, so neither carries a table recorded as absent. The regeneration is also what the table
sizes in each `.provenance.toml` are for: the vocabularies that differ between the two releases
differ because the releases do (79 clefs against 73, 664 music glyphs against 632, 786 `ly:`
Scheme procedures against 749, 92 `\paper` variables against 94), and the ones that do not differ
are identical rather than merely similar.

This matters whenever `BuiltinData` gains a table. `postcard` is not self-describing and reads
fields positionally, so a file generated before the addition no longer deserialises — and
`Embedded::get` degrades a failed deserialisation to an *empty* database rather than panicking,
which is the right behaviour and a perfect hiding place. Adding a table without regenerating every
committed file would silently empty that release's whole vocabulary, not just its new part. This is
a merge gate:
`builtins::db::tests::every_embedded_version_deserialises_with_all_of_its_tables_populated` is the
test that catches it.

Where a release is no longer installable, the alternative is to migrate the committed bytes through
a frozen copy of the previous shape and record the new tables as **absent** rather than as
empty-because-the-release-lacks-them. That path has not been needed yet.

---

## 6. The capability cache

Probing costs two process spawns, about 150 ms on a warm machine. Once is nothing; once per editor
start, per language-server restart and per CLI invocation is a tax on every interaction.

**Where**: the platform cache directory, in a `toolchain` subdirectory.

| Platform | Location |
|---|---|
| Linux | `$XDG_CACHE_HOME/lilyforge/toolchain`, else `~/.cache/lilyforge/toolchain` |
| macOS | `~/Library/Caches/LilyForge/toolchain` |
| Windows | `%LOCALAPPDATA%\LilyForge\cache\toolchain` |

`lilyforge config path` prints the resolved location. `LILYFORGE_CACHE_DIR` overrides it.

**The key** is the binary's **path, size and modification time**, all three. Upgrading LilyPond
changes at least two of them; a rebuild from source changes all three; a second installation at a
different path is simply a different key. A mismatch on any component is a miss, and a miss
re-probes. There is no time-based expiry, because time is not what makes the answer wrong.

**Clearing it**: `lilyforge toolchain refresh`, which discards every entry and probes again. Or
delete the directory; nothing in it is irreplaceable.

**A corrupt entry is not an error.** A truncated file — a machine that lost power mid-write, a
synchronisation tool that mangled it, a format from a future LilyForge — is deleted, logged at
`warn`, and re-probed.

---

## 7. Multiple installations

`ToolchainRegistry` holds every installation found. It is an ordinary value: **there is no global
one**. The IDE owns one, the language server owns one, a test owns one, and none of them can be
surprised by another's discovery run.

A caller asks for what it needs with a `VersionRequirement`:

| Spelling | Meaning |
|---|---|
| `newest` or `*` | Whichever is newest |
| `2.26.0` | Exactly that version |
| `>=2.24` | That version or newer |

A `\version "2.24.0"` statement means **at least** 2.24.0, following LilyPond's own convention that
a file declares the version it was written for. `lilybuild` resolves those against the registry and
drives `convert-ly` where a file needs upgrading.

### 7.1 Registrations: installations the user declared

Discovery finds what is findable. `lilytool::registration` holds what a *person* said: "this
installation, under this name, is one of mine". That is a decision nothing can re-derive, so unlike
the capability cache it lives in the configuration directory, is versioned, and is written
atomically.

- **Registering is not installing.** `Registrations::register` never copies, downloads or modifies
  software.
- **Forgetting is not uninstalling.** `Registrations::forget` removes a row and nothing else; the
  installation stays on disk, and if discovery can see it, it stays in the list.
- **Every path is canonicalised on the way in.** Registering `/usr/local/bin/lilypond`, a symlink to
  an installation already discovered at `/opt/homebrew/Cellar/…`, is recognised as *the same
  installation* rather than added as a second one. `ToolchainRegistry::sort` deduplicates on the
  canonical path too, which is the half `insert_all` was once missing.

A registration enters discovery through `DiscoveryOptions::explicit`, which is also what gives it
the layer-1 precedence a path the user named should have.

### 7.2 Bindings and the five precedence layers

§1's four layers are about *finding* installations. Choosing between them is a separate question
with its own precedence, computed by `lilytool::resolve::resolve` as a pure function over bindings
that have already been read:

| # | Scope | Where it is written |
|---|---|---|
| 1 | **session** | nowhere — passed to one build, never persisted |
| 2 | **target** | `<project>/.lilyforge/config.toml`, `toolchain.targets.<target id>` |
| 3 | **workspace** | `<project>/.lilyforge/config.toml`, `toolchain.binary` |
| 4 | **user** | `<config dir>/config.toml`, `toolchain.binary` |
| 5 | *(automatic discovery)* | not a binding — nobody expressed it |

Three rules the model enforces rather than documents:

- **A binding names a path, never a version.** Binding to `2.26` would silently change which binary
  a project builds with the moment another 2.26 appeared on the machine.
- **No binding lives in `lilyforge.toml`.** A binding is an absolute path on one machine; the
  manifest is shared with collaborators and checked into version control.
- **An unresolved binding is never hidden by a fallback.** A layer that names a path that is not
  there stays in the chain as an unresolved step, whatever the lower layers then produce.

`lilyforge toolchain resolve` and the IDE's **Why this LilyPond?** view both render
`ToolchainResolution::steps` — every layer, in descending precedence, *including the ones that said
nothing*, because "nobody configured this" is an answer a user needs as much as "this one won".

### 7.3 Compatibility

`lilytool::resolve::Compatibility` keeps two facts apart, because a user acts on them differently:

- the **version verdict** — compatible, newer than asked for, or older than asked for;
- the **capability shortfall** — `-d` options LilyForge depends on that this build of LilyPond does
  not accept.

Only the version decides selection, which is what `ToolchainRegistry::select` has always done, so
adding the explanation never changes which installation a project resolves to. A capability
shortfall is reported beside the choice rather than silently making it.

---

## 8. Two findings that constrain the rest of the ecosystem

Both verified on macOS 14.8 with LilyPond 2.26.0, and both bind everything that runs LilyPond.

### 8.1 `LC_ALL=C` breaks non-ASCII file names

Under `LC_ALL=C`, LilyPond **cannot open an input file whose name contains a non-ASCII character**:

```console
$ LC_ALL=C lilypond sinfonía.ly
fatal error: failed files: "sinfon??a.ly"

$ LC_ALL=C.UTF-8 lilypond sinfonía.ly       # succeeds
```

So **anything that compiles a score must use `C.UTF-8`, not `C`** — it keeps the diagnostics in
English, which is what makes them parseable, while leaving the filesystem encoding UTF-8.
`lilybuild::cmdline::resolve_locale` tries `C.UTF-8` first, confirming it against `locale -a` where
that is possible and falling back to a short list of real UTF-8 locales otherwise, always recording
on the build's `Invocation` whether the choice was confirmed or not. See `docs/BUILDS.md` §1.7.

`lilytool`'s own probe helper keeps plain `LC_ALL=C` and is right to: a probe passes no file names
at all, and `C` is the most portable spelling.

### 8.2 Paths LilyPond reports

- An **absolute** input path is echoed back verbatim. Symbolic links are **not** resolved:
`/tmp/x.ly` is reported as `/tmp/x.ly` even though `/tmp` is a link to `/private/tmp`.
- A **relative** input path is resolved against the process's *canonical* working directory, so the
  same file compiled as `x.ly` from `/tmp` is reported as `/private/tmp/x.ly`.
- The data tree in `(ly:get-option 'datadir)` **is** link-resolved, even when the binary was reached
  through a link.

**Any component mapping LilyPond's output back to a `FileId` must canonicalise both sides**, because
the same file can arrive spelled two ways within one build. See
[POSITION-ENCODING.md](POSITION-ENCODING.md) §8.

---

## 9. Security

`lilytool` executes a binary only if it is a **regular file** and only if it came from one of the
four precedence layers. Both halves matter:

- The regular-file check runs immediately before the spawn, against the real filesystem, following
  symbolic links — because the thing about to run is the link's target.
- The provenance is structural: `Candidate` has no public constructor, so the only paths that reach
  the prober are ones discovery enumerated or the caller named.

It is a small boundary and it is worth stating. [ARCHITECTURE.md](ARCHITECTURE.md) §11 observes that
a `.ly` file is a program; so is whatever a `PATH` entry happens to name, and discovery walks
directories the user may not control.

Every probe has a **timeout** (10 seconds by default) and honours a **cancellation token**, and both
**kill the child** rather than abandoning it.

---

## 10. Troubleshooting: why is my LilyPond not detected?

**Start here.**

```bash
lilyforge toolchain list --json
```

The `rejected` array lists every candidate that was considered and refused, with the reason. That is
usually the whole answer.

### It is not on `PATH` and not in a conventional location

```bash
lilyforge --lilypond /where/it/actually/is toolchain check
```

If that works, make it permanent by setting `LILYFORGE_LILYPOND`, or by putting the directory on
`PATH`.

### It is refused as "not LilyPond"

Something else of the same name is shadowing it. `which -a lilypond` shows the order; the reason in
`toolchain list --json` quotes what the refused binary actually printed.

### It is refused as too old

LilyForge requires **2.24 or later**. The version found and the version needed are both in the
message. Nothing in the ecosystem has been tested against anything older, so the refusal is a
statement of fact rather than a policy.

### Its data tree is missing or incomplete

A partial uninstall, or a copied binary without its `share/` directory. The message names the
directory LilyPond reported and which of `scm` and `ly` was absent.

### It used to work and stopped

```bash
lilyforge toolchain refresh
```

Clears the capability cache and probes again. If that fixes it, the binary changed in a way the
fingerprint did not catch — please report it.

### A binding names a path that is not there

`toolchain list --json`'s `unresolved` array, and the Toolchain Manager's own list, name the layer
and the path. The commonest cause is an installation that moved — an upgrade that changed a version
number in the path, a `brew` prefix that changed. Repoint it with `lilyforge toolchain use <PATH>`
at the same scope, or clear it with `toolchain unset` and let discovery choose again.

Until you do, builds keep working — the lower layers still supply an installation — but they are
coming from a *different* LilyPond, which `toolchain resolve` says in as many words.

### Everything looks right and it still is not found

```bash
lilyforge -vv toolchain list
```

`debug` logs every candidate considered and the decision taken; `trace` logs the probe command lines
and their raw output.

---

## 11. Related documents

- [ARCHITECTURE.md](ARCHITECTURE.md) §3.2 — `lilytool`'s charter.
- [CLI.md](CLI.md) — the `toolchain` command group.
- [POSITION-ENCODING.md](POSITION-ENCODING.md) §8 — what LilyPond's own positions mean.
- [NON-GOALS.md](NON-GOALS.md) — why LilyForge does not ship a LilyPond.
- [adr/0007-svg-primary-backend.md](adr/0007-svg-primary-backend.md) — why the SVG backend is
  required.
- [adr/0009-out-of-process-lilypond.md](adr/0009-out-of-process-lilypond.md) — why LilyPond is
  invoked and never linked.
