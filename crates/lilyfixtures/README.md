# `lilyfixtures`

> **Foundations layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented

Owns the shared corpus of `.ly` fixtures — minimal files, exotic syntax, markup, lyrics, chord mode,
embedded Scheme, files with expected errors, large generated scores — categorised and addressable by
name, plus the harness for tests requiring a real LilyPond installation. It does not own the tests
themselves, which live with the code they test.

**The corpus itself is [`fixtures/`](../../fixtures/), and
[`fixtures/README.md`](../../fixtures/README.md) is the document to read** if you are adding a
fixture or selecting a subset. This file is about the crate that reads it.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`.

## It is a dev-dependency, with one named exception

[ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1(6): test support appears only under
`[dev-dependencies]`, and `cargo xtask check-layers` refuses a normal dependency on it.

The exception is `apps/lilyforge-cli`, whose `fixtures` command group needs the corpus at run time.
It has it as an **optional dependency behind a non-default feature**, which keeps what the rule
protects — a plain `cargo build` produces a `lilyforge` with no test support in it — and
`layers.toml` permits the edge on exactly those terms, checking both conditions. The full reasoning
is in `layers.toml`; the shorter version is in [CLI.md](../../docs/CLI.md) §4.4.

## Modules

| Module | Owns |
|---|---|
| `error` | `FixtureError`, every variant naming the fixture as well as the path |
| `corpus` | `Corpus`, `Fixture`, `FixtureMeta`, `FixtureFilter`, `Category`, `Expectation` |
| `generate` | The `large` category's deterministic generator |
| `harness` | `TempTree`, `materialise`, `memory_vfs` |
| `verify` | Declared expectations checked against a real LilyPond |
| `gate` | `require_lilypond`, and the visible skip that makes it honest |
| `snapshot` | The `insta` naming convention |

## Four properties worth knowing

**A skipped test is never a passing test.** `require_lilypond()` prints, visibly, on standard error,
every time it returns `None`. The failure this prevents is specific and has happened to every
project that ever gated a test on an external tool: CI stops installing it, every gated test skips,
the suite goes green, and nobody notices for six months.

**Every declared expectation has been observed.** Not intended, not guessed — compiled with a real
LilyPond and checked. `lilyforge fixtures verify` re-checks the whole corpus and the gated test in
`tests/corpus.rs` runs the same work. A fixture whose declared expectation is wrong is worse than no
fixture, because every test that selects on the expectation then asserts something false.

**Nothing is ever compiled where it lies.** Everything goes through a temporary tree that is unique
per call and removed on drop, so `cargo test -j 16` cannot race on output names and the working tree
stays clean.

**The generator is deterministic.** No randomness, a fixed seed, byte-identical output on every
machine. `groblens`'s central invariant is that an instrumented build produces byte-identical layout
to an uninstrumented one, and it checks that over this corpus; an input that differed between the
two runs would make the comparison meaningless.

## Using it

```toml
[dev-dependencies]
lilyfixtures = { path = "../lilyfixtures" }
```

```rust
use lilyfixtures::{Category, Corpus, FixtureFilter, memory_vfs, require_lilypond};

let corpus = Corpus::load()?;
let markup = corpus.select(&FixtureFilter::new().with_category(Category::Markup));
let vfs = memory_vfs(&markup)?;

if let Some(toolchain) = require_lilypond() {
    assert!(lilyfixtures::verify(&toolchain, &markup)?.is_clean());
}
```

`LILYFORGE_FIXTURES_DIR` relocates the corpus; `LILYFORGE_SKIP_LILYPOND_TESTS` skips the gated tests
deliberately, and still prints.

## Measured performance

Same machine as [`lilytool`](../lilytool/README.md): Apple M3 Max, 16 cores, 64 GB, macOS 14.8.7.

| Operation | Target | Measured |
|---|---|---|
| `Corpus::load`, 116 fixtures, warm | < 20 ms | **≈ 1.1 ms** |

Measured as the difference between repeated `lilyforge fixtures list` and `lilyforge config path`
invocations of the release binary, which isolates the corpus load from process start. The generated
fixtures already existed, which is the normal case — the first load after a clean checkout also
writes about a megabyte.

## API reference

The crate is not published — it is `publish = false`, and whether that changes is settled before
the first public release. Build the rustdoc locally:

```bash
cargo doc --package lilyfixtures --no-deps --open
```
