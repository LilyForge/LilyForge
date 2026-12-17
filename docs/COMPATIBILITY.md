# Compatibility

> **Purpose**: say what a new version of LilyForge may change, what it may not, and what happens to
> your files when you go forward or back.
> **Audience**: users, people who script LilyForge or build on it, contributors changing a format.

The promises below start with the first published beta. Before it, anything may change.

## 1. Versions

LilyForge has one version, shared by the desktop application, the command line, the language server
and every crate. It follows [Semantic Versioning](https://semver.org/):

| Version | What it may change |
|---|---|
| `0.9.0-beta.N` | Fix defects, improve documentation and performance, and extend a contract compatibly. A breaking change to a **stable** contract is allowed only with an accepted RFC and a migration |
| `0.9.0-rc.N` | Fix the defects that block the release, and nothing else |
| `1.0.0` and later | Break a **stable** contract only in a new major version |

No new feature area is added between the first beta and 1.0.

## 2. What is covered

**Stable**: changes only as §1 and §3 allow. **Provisional**: usable and documented, may still
change in any version before 1.0, with an entry in the changelog. **Internal**: may change or
disappear at any time; do not build on it.

| Contract | Level | Version | Checked by |
|---|---|---|---|
| `lilyforge.toml`, the project manifest | Stable | `manifest_version`, 1 and 2 | `crates/lilyproject/tests/persisted_formats.rs` |
| Settings, `config.toml` (user and project) | Stable | None: each key stands alone | `crates/lilybridge/tests/persisted_formats.rs` |
| Snippet files | Stable | `schema-version` 1 | `crates/lilyproject/tests/persisted_formats.rs` |
| Theme files | Stable | `schema-version` 1 | `crates/lilybridge/tests/persisted_formats.rs` |
| Instrumentation specifications | Stable | `spec-version` 1 | The published [schema](instrumentation-spec.schema.json) and the generated-project tests |
| The recovery journal | Stable to read | `schema_version` 1 | `crates/lilyproject/tests/persisted_formats.rs` |
| Registered LilyPond installations, `toolchains.json` | Stable to read | `version` 1 | `crates/lilytool/tests/persisted_formats.rs` |
| Session, recent projects and trusted projects | Stable to read | None | `crates/lilyproject/tests/persisted_formats.rs` |
| `lilyforge` commands, options and exit codes | Stable | The product version | A recorded snapshot of the whole command line |
| `lilyforge --json` documents | Stable | The product version | Recorded shapes of the documents that do not depend on the machine |
| The standard LSP capabilities of `lilyls-server` | Stable | LSP | A recorded snapshot of the `initialize` answer |
| The `lilyforge/*` LSP extensions | Provisional | `EXTENSIONS_VERSION` 1 | Their own tests |
| The bridge protocol between the interface and Rust | Provisional | `1.0`, negotiated | Every schema archived under `crates/lilybridge/schemas/v1/` |
| The grob manifest, the trace and the performance trace | Provisional | Each carries its own | Their readers' tests |
| The Rust crates as libraries | Provisional | The product version | Not published on crates.io |
| Caches, logs and everything under `.lilyforge/` not named above | Internal | — | — |

"Stable to read" means that a later version always reads the file. Its layout is not meant for other
programs.

Human-readable output, log lines, the wording of messages and the layout of the interface are not
contracts. A script reads `--json` and the exit code.

## 3. What counts as compatible

**In a file or a setting**, a version may add an optional key, or accept a value it used to refuse.
It may not remove or rename a key, narrow what a key accepts, or give an existing key another
meaning.

**In a `--json` document**, a version may add a key. A reader ignores keys it does not know. A key
may not disappear, change its type or become null where it never was.

**On the command line**, a version may add a command or an option. It may not remove or rename one,
change a default, or give an exit code another meaning.

**In the language server and the bridge**, a version may add an optional field, a capability or a
method. [BRIDGE-PROTOCOL.md](BRIDGE-PROTOCOL.md) §4 has the rules for the bridge.

Each contract is compared with its recorded state by a test. A change that breaks one fails that
test, and changing the recorded state is part of the review.

### Files that refuse an unknown key

Snippets, themes, instrumentation specifications and the recovery journal refuse keys they do not
know, so a misspelt one is reported rather than ignored. Adding any key to one of them therefore
raises its version number, even when the key is optional: that number is what tells an older
LilyForge that the file is newer rather than damaged.

`lilyforge.toml` raises `manifest_version` only in a manifest that uses the new key. A project that
does not use it stays readable by older versions.

## 4. Upgrading

A new version reads every file an earlier beta or release wrote. Where a format changes, the new
version converts the file when it next writes it, never when it only reads it. Nothing needs to be
exported or converted by hand.

Projects, settings, snippets, themes, sessions and recovered text are kept outside the application,
so installing a version does not touch them.

## 5. Going back

An older LilyForge never deletes your text, your snippets, your settings or a key of your project
because it does not understand it.

| File written by a newer version | What the older one does |
|---|---|
| `lilyforge.toml` | Opens the project, uses the keys it knows, keeps the others, and says so |
| `config.toml` | Uses the settings it knows and lists the others as unknown |
| Snippets | Shows that scope as empty, says why, and refuses to write to the file |
| Recovered text | Leaves it where it is and does not show it. If you edit the same file, it is set aside under a `.broken-…` name and kept |
| Registered installations | Refuses the file without changing it, and finds LilyPond automatically |
| Themes and instrumentation specifications | Refuses the file and says why |
| Session and recent projects | Uses what it knows; the rest is lost when it next saves. A file it cannot read at all is kept under a `.broken-…` name |
| Caches | Rebuilds them |

Before going back, save your work and restore or export anything in the Recovery Centre: an older
version cannot show you recovered text it does not understand.

[UPDATES.md](UPDATES.md) explains how to install an earlier version.

## 6. Deprecation

Something that is to be removed from a stable contract is first marked as deprecated, in the
changelog and where it is used: a warning for a setting or an option, a note in the documentation
for a field. It keeps working for at least one release after that, and is removed only in a new
major version.

## 7. Breaking a contract before 1.0

Between the first beta and 1.0, a change that breaks a stable contract needs all of this before it
is merged:

1. An issue that states the problem, at least two real alternatives, and what breaks for whom.
2. The maintainer's written acceptance on that issue, and an [ADR](adr/README.md) recording the
   decision.
3. A new version number for the format or the protocol, and code that still reads the previous one.
4. A new sample or snapshot beside the old one. The old one is never edited: it stands for a file on
   somebody's disk.
5. An entry in the changelog and in the release notes that says what to do.

The only exception is a fix for lost data or for a vulnerability, which may come first and be
documented with the release.

## 8. For contributors

The bridge schemas under `crates/lilybridge/schemas/v1/` are the protocol as first published. They
are taken again only when the protocol's major version changes:

```bash
cargo xtask gen-schema --out crates/lilybridge/schemas/v1
```

An added field or method needs no change there. The samples of the persisted files live in each
crate's `tests/formats/`. Add the new key to the sample the first time a release writes it; after
that, the sample is closed.
