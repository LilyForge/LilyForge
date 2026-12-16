# Toolchain discovery and the fixture corpus

Two things everything else depends on: LilyForge knowing which LilyPond is on the machine and what
it can do, and every crate testing against the same set of inputs.

The reference documents are [`docs/TOOLCHAIN.md`][toolchain] and [`fixtures/README.md`][fixtures].
This page is the orientation.

[toolchain]: https://github.com/LilyForge/LilyForge/blob/main/docs/TOOLCHAIN.md
[fixtures]: https://github.com/LilyForge/LilyForge/blob/main/fixtures/README.md

---

## Finding LilyPond

LilyForge never installs, downloads or bundles LilyPond. It finds the one you have.

```console
$ lilyforge toolchain list
* 2.26.0 /opt/homebrew/bin/lilypond
  data tree       /opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0
  guile           3.0.11
  found via       a directory on PATH
  identified      the Scheme interface
```

Four precedence layers are searched in order — an explicit path, `LILYFORGE_LILYPOND`, `PATH`, then
the platform's conventional locations — and **every installation records which layer found it**,
because "why did it pick that one?" is the question a user asks when discovery surprises them.

If it does not find yours, `lilyforge toolchain list --json` has a `rejected` array with a reason
for every candidate it refused. That is usually the whole answer.

### Ask the program, do not read its prose

LilyPond will tell you its version two ways. `lilypond --version` prints `GNU LilyPond 2.26.0
(running Guile 3.0)` — or, on an Italian machine, `GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)`.
The numbers survive translation; the words do not.

So LilyForge asks in Scheme instead:

```console
$ lilypond -e '(begin (display (ly:version)) (newline) (display (version)) (newline))'
(2 26 0)
3.0.11
```

A datum from the program's own accessor. Not translated, not reformatted between releases, and more
precise — the banner says `3.0`, this says `3.0.11`. The banner is the fallback, and which channel
answered is recorded on every toolchain.

### Capabilities are probed, never tabulated

There is no version-number lookup table anywhere in `lilytool` and there must never be one. What an
installation supports is read from `lilypond -dhelp` and `lilypond --help`, every time.

That is not fastidiousness. The ecosystem will meet LilyPond releases that postdate any given
LilyForge release, distribution builds with options compiled out, and users' own builds from source.
A table is a claim about a program we have not seen; a probe is a measurement of the one in front of
us, and the two differ exactly when it matters — 2.24 has no `cairo` backend and 2.26 does, which
the probe simply reports.

Probing costs two process spawns, so it is cached, keyed on the binary's path, size and modification
time. `lilyforge toolchain refresh` clears it.

---

## The fixture corpus

`fixtures/` holds 126 `.ly` files in thirteen categories, with `fixtures/manifest.toml` recording
what each is for and what LilyPond does with it. It has grown as later steps needed new material —
the `collisions` category arrived with the collision analysis — and every addition follows the same
rule below: a declared expectation is a claim, checked against a real compiler.

```console
$ lilyforge fixtures list --category errors --features fixtures
20 of 126 fixtures in /…/fixtures
  errors/bad-duration          fails-to-compile   errors durations
  errors/unknown-command       fails-to-compile   errors commands
  …
```

### Why it exists before the parser does

`lilyparse`'s conformance rests on **differential testing**: everything LilyPond accepts must parse
without error, and everything it rejects must produce a diagnostic. That claim is only as good as
the set it is made over.

Building the corpus **before any parser exists** is what keeps it honest. A corpus assembled
afterwards is one that has been quietly shaped to whatever the parser happens to handle, and the
conformance figure it produces means nothing.

### The expectation is a claim, and it is checked

Every fixture declares what LilyPond does with it — `compiles`, `compiles-with-warnings`, or
`fails-to-compile` with a reason — and every one of those has been **observed** rather than assumed:

```bash
cargo run --bin lilyforge --features fixtures -- fixtures verify
```

Five declarations were wrong when the corpus was first written and were corrected against what
LilyPond actually does. A fixture whose declared expectation is wrong is worse than no fixture,
because every test that selects on the expectation then asserts something false.

### Using it from a test

```rust
use lilyfixtures::{Category, Corpus, FixtureFilter, memory_vfs, require_lilypond};

let corpus = Corpus::load()?;
let markup = corpus.select(&FixtureFilter::new().with_category(Category::Markup));

// In memory, with no filesystem involved from here on.
let vfs = memory_vfs(&markup)?;

// The part that needs a compiler announces itself when it cannot run.
if let Some(toolchain) = require_lilypond() {
    assert!(lilyfixtures::verify(&toolchain, &markup)?.is_clean());
}
```

`require_lilypond()` **prints, visibly, whenever it declines to run**. A skipped test is never a
passing test: the failure that prevents is CI quietly stopping to install LilyPond, every gated test
skipping, the suite going green, and nobody noticing for six months.

---

## Two findings worth knowing before you write code that touches either

Both were measured on real installations, and both constrain everything that runs LilyPond.

**`LC_ALL=C` stops LilyPond opening a file whose name contains a non-ASCII character.**

```console
$ LC_ALL=C lilypond sinfonía.ly
fatal error: failed files: "sinfon??a.ly"
$ LC_ALL=C.UTF-8 lilypond sinfonía.ly       # succeeds
```

Anything that compiles a score must use `C.UTF-8`. `lilytool`'s probe helper keeps plain `C` and is
right to — a probe passes no file names at all.

**LilyPond's diagnostic columns are 1-based Unicode code points, not byte offsets.** Verified with
two-byte and four-byte characters; `docs/POSITION-ENCODING.md` §6 shows the measurement. Converting
one as if it were the other is silently correct on ASCII and silently wrong on everything else,
which is the worst shape a bug can have.
