# The LilyForge fixture corpus

> **Purpose**: the shared set of `.ly` inputs every crate in the ecosystem tests against.
> **Audience**: anyone writing a test, and anyone adding a fixture.

The reader is [`crates/lilyfixtures`](../crates/lilyfixtures/); the metadata is
[`manifest.toml`](manifest.toml).

---

## 1. Why this exists, and why it exists *now*

Every crate in the workspace writes tests. Without a common corpus, each invents its own — and the
**differential testing** `lilyparse`'s conformance depends on becomes impossible, because there is
no single set of inputs both sides are measured against. The claim is that everything LilyPond
accepts parses without error and everything it rejects produces a diagnostic, and a claim like that
is only as good as the set it is made over.

Building it **before any parser exists** is deliberate. A corpus assembled after the parser is a
corpus that has been quietly shaped to whatever the parser happens to handle, and the conformance
figure it produces means nothing.

---

## 2. Layout

```text
fixtures/
├── manifest.toml          every fixture's metadata, one entry each
├── README.md              this file
├── minimal/               the smallest valid inputs
├── syntax/                every lexical mode and the constructs that nest
├── scheme/                embedded Scheme, up to three levels deep
├── markup/                \markup and \markuplist
├── lyrics/                \lyricmode, \addlyrics and their punctuation
├── structure/             \book, \bookpart, \score, \layout, \paper, \header
├── includes/              include hierarchies, a search path, a cycle, a missing file
│   └── parts/             files meant to be included rather than compiled
├── overrides/             \override, \tweak, \set, \revert, \once
├── errors/                inputs LilyPond rejects
├── unicode/               non-ASCII text, astral-plane characters, a non-ASCII file name
├── encoding/              line endings and a byte-order mark
├── collisions/            deliberate typographic collisions
└── generated/             the `large` category — GIT-IGNORED, see §6
```

### Categories and their floors

Each category has a **minimum** the corpus must meet, and holds at least that many today. The floors
are encoded in `lilyfixtures::Category::minimum` and checked by a test, so a category that falls
below one fails the build rather than a review. **124 fixtures in total**, including two
cascading-recovery fixtures under `errors/` (the parser's two worked recovery examples), one
token-level-recovery fixture under `syntax/`, a mid-file `\language` change and a grace note at the
very start of a piece, both under `syntax/`, and a mis-scoped `\override` under `overrides/`.

| Category | Minimum | Held | What it holds |
|---|---|---|---|
| `minimal` | 5 | **5** | A bare note; `\version` alone; an empty music expression |
| `syntax` | 20 | **25** | Every lexical mode — note, chord, lyric, markup, figure, drum — nested constructs, both comment forms, token-level error recovery, a mid-file `\language` change, a grace note at the very start of a piece |
| `scheme` | 10 | **10** | `#(…)`, `$(…)`, `#{ … #}`, including a case nested three levels deep |
| `markup` | 10 | **10** | Variable-arity commands, `\markuplist`, nesting, non-ASCII |
| `lyrics` | 8 | **8** | `\lyricmode`, `\addlyrics`, melismata, extenders, hyphens, stanzas |
| `structure` | 8 | **8** | `\book`, `\bookpart`, several `\score`, `\layout`, `\paper`, `\header` at three levels |
| `includes` | 6 | **6** | Relative, search-path and data-tree resolution; a cycle; a missing file |
| `overrides` | 10 | **12** | Conflicting and nested cases, a mis-scoped override — the raw material for the semantic model and property provenance |
| `errors` | 15 | **20** | Unbalanced braces (including the two cascading-recovery scenarios), unknown commands, bad durations, Scheme errors, a bad `\version` |
| `unicode` | 5 | **5** | Non-ASCII in lyrics, titles, markup and **file names**, including an astral-plane character |
| `encoding` | 4 | **5** | CRLF, LF, CR, mixed, and a UTF-8 byte-order mark |
| `collisions` | 6 | **6** | Known, deliberate typographic collisions — the corpus for the collision analysis |
| `large` | 3 | **3** | A multi-movement work, a dense orchestral page, a file over 5 000 lines |

---

## 3. The metadata

One `[[fixture]]` entry per fixture in `manifest.toml`, rather than a sidecar file beside each
`.ly`. That choice was made for three reasons: `Corpus::load` is one file read instead of a
directory walk and a hundred reads; a fixture and its metadata cannot drift apart unnoticed, because
an entry with no file and a file with no entry are both single-line diffs *and* both are checked by
a test; and adding a fixture is reviewable as one hunk of music beside one hunk of claims.

```toml
[[fixture]]
id = "errors/unknown-command"
category = "errors"
path = "errors/unknown-command.ly"
description = "A backslash command that does not exist in the installation, the commonest mistake in real files."
expectation = { kind = "fails-to-compile", reason = "the command does not exist" }
tags = ["errors", "commands"]
source = { origin = "original" }
```

| Field | Required | Meaning |
|---|---|---|
| `id` | yes | The stable identifier tests address it by. Always `category/name` |
| `category` | yes | One of the thirteen. A name that is not one is a parse failure, not a new category |
| `path` | yes | The file, relative to this directory |
| `description` | yes | What it exercises **and why it exists**. Not a restatement of the file name; a test requires at least six words |
| `expectation` | yes | `compiles`, `compiles-with-warnings`, or `fails-to-compile` with a `reason` |
| `tags` | yes | Free-form labels for selecting subsets |
| `source` | yes | `{ origin = "original" }`, or where it came from and its licence — see §5 |
| `min_lilypond`, `max_lilypond` | no | The version range it applies to, as `"2.24"` or `"2.24.0"` |
| `includes` | no | **6** | Other files it `\include`s, so that materialisation copies them too |
| `include_path` | no | Directories LilyPond must be given as `-I` |
| `generated` | no | `true` for the `large` category; see §6 |

`manifest_version` at the top of the file is the schema version. The metadata has grown once
already, for differential testing, and a manifest written to a newer schema than the reader
understands is refused by name rather than half-read.

---

## 4. The expectation is a claim, and it is checked

**Every `expectation` in the manifest has been observed**, by compiling the fixture with a real
LilyPond. Re-check the whole corpus at any time:

```bash
cargo build --features fixtures -p lilyforge-cli
./target/debug/lilyforge fixtures verify
```

It exits `4` on any disagreement and prints a table of declared against observed. The same work runs
as a gated test in `crates/lilyfixtures/tests/corpus.rs`.

A fixture whose declared expectation is wrong is **worse than no fixture**, because every test that
selects on the expectation then asserts something false.

Two things the verification does that are worth knowing:

- It compiles with **`--loglevel=WARN`**, not `--silent`. `--silent` is `--loglevel=ERROR` and hides
  every warning, under which `compiles-with-warnings` would be indistinguishable from `compiles`.
- It compiles with **`--svg`**, not `-dbackend=svg`. The latter sets the backend and leaves the
  *format* at its PDF default, and then warns "ignoring unsupported formats (pdf)" on every single
  compilation — which would make the entire corpus look like it compiles with warnings.

---

## 5. Adding a fixture

1. **Write the `.ly` file** in the right category directory. Give it a `\version` statement — a test
   requires one — and a comment saying what it is for, because the file is read by people as well as
   by parsers.
2. **Add its `[[fixture]]` entry** to `manifest.toml`, in identifier order.
3. **Verify the expectation** rather than guessing it:
   ```bash
   ./target/debug/lilyforge fixtures verify --id <your/fixture>
   ```
4. **Run the corpus tests**: `cargo test -p lilyfixtures`.

### The licensing rule

**Original fixtures are the default and the strong preference.** Do not copy example scores out of
the LilyPond documentation, or out of a published edition, without recording the licence:

```toml
source = { origin = "LilyPond Notation Reference §2.1", licence = "GPL-3.0-or-later" }
```

A non-original fixture with no licence fails `nothing_external_is_carried_without_a_licence`. The
LilyPond documentation is GPL-3.0-or-later while the Rust crates are `MIT OR Apache-2.0`; see
[LICENSING.md](../docs/LICENSING.md).

---

## 6. The `large` category is generated, not committed

`fixtures/generated/` is **git-ignored**. The three fixtures in it are about a megabyte of `.ly`
that says the same thing four thousand times, and [CONVENTIONS.md](../docs/CONVENTIONS.md) §8
forbids committing what the build can produce.

The generator is `crates/lilyfixtures/src/generate.rs`, and `Corpus::load` writes any missing file
on first use. On a tree where they already exist that costs one `stat` each.

`large/long-file` puts its length in **one note per line** and a preamble of five hundred named
phrases, of which the score plays sixty. That is what a real part-book looks like, and it is what
keeps a five-thousand-line fixture compiling in three seconds rather than a minute: LilyPond costs
about 30 ms per bar *engraved*, so the parser sees the whole file and the engraver sees a page.

It is **deterministic** — a linear congruential generator with a fixed seed, no randomness anywhere
— and that is load-bearing rather than tidy. `groblens`'s central invariant is that an instrumented
build produces byte-identical layout to an uninstrumented one, and it checks that over this corpus;
an input that differed between the two runs would make the comparison meaningless. The performance
benchmarks run over the same files, and a benchmark whose input changes measures nothing.

To regenerate by hand, delete the directory and run anything that loads the corpus.

---

## 7. Using the corpus from a test

```rust
use lilyfixtures::{Category, Corpus, ExpectationKind, FixtureFilter, memory_vfs, require_lilypond};

let corpus = Corpus::load()?;

// Everything LilyPond rejects.
let rejected = corpus.select(&FixtureFilter::new().with_expectation(ExpectationKind::FailsToCompile));

// One category, in memory, with no filesystem involved from here on.
let markup = corpus.select(&FixtureFilter::new().with_category(Category::Markup));
let vfs = memory_vfs(&markup)?;

// The part that needs a compiler announces itself when it cannot run.
if let Some(toolchain) = require_lilypond() {
    let report = lilyfixtures::verify(&toolchain, &markup)?;
    assert!(report.is_clean());
}
```

Two ways to get at the files, because tests need two different things:

- **`materialise`** copies a selection into a fresh temporary directory, includes and all,
preserving
  the relative layout so `\include "parts/common.ily"` resolves. For tests that run a real LilyPond.
  Removed on drop, unique per call, safe under concurrent test execution.
- **`memory_vfs`** builds a `lilycore::Vfs` over `MemoryFileSystem` holding the same selection,
under `/lilyforge-fixtures/`. For everything else.

**Nothing ever compiles a fixture where it lies.** That would write `.pdf`, `.log` and `.midi` files
into this directory, and two tests doing it at once would race on the same output names.

### The gate

`require_lilypond()` returns the installed toolchain or `None` — and **prints, visibly, on standard
error, every time it returns `None`**. A skipped test is never a passing one
([CONVENTIONS.md](../docs/CONVENTIONS.md) §6): the failure this prevents is CI quietly stopping to
install LilyPond, every gated test skipping, the suite going green, and nobody noticing for six
months.

`LILYFORGE_SKIP_LILYPOND_TESTS=1` skips them deliberately, and still prints.

### Snapshot names

`<crate>__<subject>`, from `lilyfixtures::snapshot_name`. The same fixture is snapshotted by several
crates — the parser's tree, the builder's log, the inspector's manifest — and a review that sees
`bare_note.snap` three times cannot tell which is which.

---

## 8. Project fixtures — `fixtures/projects/`

Deliberately **not** part of the `[[fixture]]`/`Category` system §§2–3 describe. Those fixtures are
one `.ly` file each, addressed by `lilyfixtures::Corpus`; a project fixture is a **whole directory
tree** — a manifest, several sources, sometimes a `.gitignore` — which does not fit `FixtureMeta`'s
shape without distorting it. `lilyfixtures::projects` is the parallel, smaller API this needs:
`ProjectFixture` (an id, a description, a root, a file list), `projects::all()` reading the
catalogue at `fixtures/projects/manifest.toml`, and `materialise_project` copying a tree into a
fresh temporary directory exactly as [`materialise`](#7-using-the-corpus-from-a-test) does for
single files.

Each fixture is a directory of the same name as its `[[project]]` entry's `id`, with a
`project.toml`-free layout — the catalogue at `fixtures/projects/manifest.toml` is the single
source of id and description, so a fixture's own directory carries only the files `lilyproject`'s
tests actually open.

| Fixture | Exercises |
|---|---|
| `manifest-full` | Every `lilyforge.toml` key populated |
| `manifest-broken` | Unknown keys, wrong types, a missing `project.name` |
| `manifest-future` | `manifest_version = 99`, for the degraded read-only mode |
| `manifest-less` | `.ly` files and no manifest at all |
| `includes-deep` | A four-level include hierarchy with a shared leaf reached two ways (a diamond) |
| `includes-cycle` | A genuine two-file cycle |
| `includes-missing` | An `\include` of a file that does not exist |
| `includes-shadowed` | A local file that must win over anything a data tree or `-I` entry could provide |
| `includes-system` | `\include "english.ly"`, resolved into the LilyPond data tree |
| `parts` | A score plus three part entry points, all sharing `lib/` |
| `gitignored` | A `.gitignore` exclusion and a `files.exclude` exclusion, layered |
| `unicode-tree` | A non-ASCII directory name and an astral-plane character in a file name |
| `outdated-version` | An entry declaring `\version "2.18.0"`, below any current installation, for `lilybuild::version::resolve_version` |
| `page-break` | One score with a mid-piece `\pageBreak`, so a build produces two SVG pages from one source `Span` — the one-to-many case `lilybuild::pointclick::SourceMap::at` must handle |

**Not yet present: `large-tree`**, a very large project tree generated by a committed generator into
a git-ignored directory, on the same terms as `large` in §6. A fixture this large earns its own
generator rather than a rushed one, and its absence is recorded here rather than silently skipped.

`git add -f` is required for `fixtures/projects/gitignored/ignored.ly`: that fixture's own
`.gitignore` matches the name `ignored.ly`, which — being a nested `.gitignore` inside this
repository — would otherwise also hide the file from the outer repository's `git status`.

---

## 9. Related documents

- [ARCHITECTURE.md](../docs/ARCHITECTURE.md) §3.3 — `lilyfixtures`' charter.
- [CLI.md](../docs/CLI.md) §4.4 — the `fixtures` command group.
- [CONVENTIONS.md](../docs/CONVENTIONS.md) §6 — the testing rules this corpus serves.
- [PROJECTS.md](../docs/PROJECTS.md) — what `fixtures/projects/` exercises, and why each fixture is
  shaped the way it is.
- [TOOLCHAIN.md](../docs/TOOLCHAIN.md) §8.1 — why nothing here compiles under `LC_ALL=C`.
