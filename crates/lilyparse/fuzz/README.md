# `lilyparse-fuzz`

`cargo-fuzz` harness for `lilyparse::parser::parse`. Standard `cargo-fuzz` layout: a standalone
crate with its own `[workspace]` table, excluded from the root workspace entirely (`cargo metadata`
at the repository root does not mention it; `cargo xtask check-layers` has no awareness it exists) —
the same discipline `xtask` itself already has, for the same reason: this crate is build/test
tooling, never a dependency edge in the ecosystem's own graph.

## Running it

Needs a nightly toolchain (`cargo-fuzz` requires it) and `cargo-fuzz` itself, neither of which
`rust-toolchain.toml` pins for the main workspace:

```bash
rustup toolchain install nightly
cargo install cargo-fuzz --locked
cd crates/lilyparse/fuzz
cargo +nightly fuzz run parse
```

Add `-- -max_total_time=120` (seconds) to bound a local run the way CI's own `fuzz` job does.

## The corpus

`corpus/parse/` is **committed**, seeded from a cross-section of `fixtures/` (minimal, syntax,
errors, scheme, markup, overrides, unicode) and then minimised with `cargo +nightly fuzz cmin
parse`. This is a deliberate departure from the common convention of `.gitignore`-ing a fuzz
corpus:

- The corpus **is** the regression-test evidence for every crash this target has ever found.
  `tests/fuzz_corpus.rs`, in the parent `lilyparse` crate, replays every file in it on ordinary
  `cargo test` (stable Rust, no `cargo-fuzz` needed) — a corpus nobody commits is a corpus that
  regression-tests nothing between one contributor's machine and the next.
- It stays small by construction: `cargo fuzz cmin` keeps only the inputs that contribute new
  coverage, and this crate's own no-panics discipline (`crates/lilyparse/src/lib.rs`'s own
  rustdoc) means the corpus should not be expected to grow the way a corpus chasing a genuinely
  hard-to-reach bug would.

Regenerate it after a grammar change:

```bash
cd crates/lilyparse/fuzz
cargo +nightly fuzz run parse -- -max_total_time=120   # explore for new coverage
cargo +nightly fuzz cmin parse                          # minimise back down
```

## A crash found here becomes a regression fixture

The rule: a crash `cargo fuzz run` finds is fixed in `lilyparse` itself, and the minimised crashing
input (`cargo fuzz tmin`) is committed under `corpus/parse/` (or, if it duplicates something the
fixture corpus already covers more legibly, ported there instead) — not left as a standing
`artifacts/` file nobody re-runs.
