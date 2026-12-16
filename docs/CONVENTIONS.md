# Conventions

> **Purpose**: the binding rules that make many independent changes produce one
> coherent codebase.
> **Audience**: anyone writing code, documentation or commits in this repository.

These are rules, not suggestions. Where a rule can be checked mechanically, CI checks it. Where it
cannot, it is a review obligation.

## 0. Language

**This project is written in British English**, in documentation, rustdoc, comments, commit
messages and user-facing strings: *licence* (noun), *behaviour*, *colour*, *analyse*,
*optimisation*, *organise*, *centre*.

Two deliberate exceptions, both forced by external contracts:

- **Identifiers keep the spelling of the API they mirror.** LilyPond's `color` grob property is
  `color` in our code. Rust's `std` spellings are used as they are.
- **Established technical terms keep their conventional form** — `serialize` where a trait or crate
  name requires it.

The user interface ships English and Italian locales; the English locale follows this rule.

---

## 1. Rust

### 1.1 Toolchain and lints

- **Edition 2021.** MSRV is declared in `rust-toolchain.toml` and tested in CI, so that raising it
  is a deliberate act rather than an accident.
- **Every crate carries `#![deny(missing_docs)]` and `#![forbid(unsafe_code)]`** at the crate root.
  An exception to either requires an ADR. [ADR-0014](adr/0014-native-termination-barrier.md) permits
  `deny(unsafe_code)` in the desktop binary, with unsafe operations confined to its macOS native
  termination module. Every library still forbids unsafe code.
- `cargo clippy --workspace -- -D warnings` and `cargo fmt --check` must pass. Warnings are not
  tolerated; a lint that is genuinely wrong is silenced at the narrowest possible scope with a
  comment saying why.

### 1.2 Errors

- **Libraries define their own error enums with `thiserror`.** Every public fallible function
  returns a typed error.
- **`anyhow` is permitted only in binaries** — `apps/*` and `xtask`. It must never appear in a
  crate's public API.
- **Library errors are never stringly-typed.** An error carrying only a `String` cannot be matched
  on and forces callers to parse prose.
- Errors crossing a crate boundary carry enough context to be actionable without a debugger: which
  file, which position, which operation.

### 1.3 Naming and structure

- Crates are named as listed in [ARCHITECTURE.md](ARCHITECTURE.md); modules are `snake_case`.
- **No `utils`, `helpers`, `common`, `misc` or `shared` modules.** If a name cannot be found for a
  module, the boundary is wrong. This rule has no exceptions; such modules are where architecture
  goes to die.
- **`pub(crate)` is the default.** Anything not part of the documented contract is not `pub`.
  Public API surface is deliberate and minimal, and internal types are not re-exported by accident.
- **Newtypes for all identifiers.** No bare `u32`, `usize` or `String` crosses a public API
  boundary as an identifier. `FileId`, `GrobId`, `ToolchainId` — never `id: u32`.
- Prefer `&str` and slices in arguments, owned types in returns, and accept `impl Into<_>` only
  where it genuinely reduces caller friction.

### 1.4 Panics

**No `unwrap()` or `expect()` outside tests**, with one exception: where an invariant is proven
immediately above the call, and documented in a comment on the same line.

```rust
// Non-empty: checked by the guard above.
let first = candidates.first().expect("candidates is non-empty");
```

Slicing, indexing and integer division are panics in disguise; prefer `get()`, `checked_*` and
explicit handling.

### 1.5 Features and dependencies

- **Feature flags are additive and documented.** `--no-default-features` must build, and feature
  combinations are tested by the `features` CI job: nothing, each feature alone, and all of them.
- **Every new dependency must be justified in the change that introduces it**, and recorded in
  [DEPENDENCIES.md](DEPENDENCIES.md). Prefer widely used, maintained crates with a licence
  compatible with our own.
- `cargo deny` gates licences and advisories in CI.

---

## 2. TypeScript

Applies to every TypeScript package in the repository.

- **`strict: true` and `noUncheckedIndexedAccess: true`.** No `any` without an inline comment
  justifying it.
- **No domain logic.** A file under `apps/lilyforge/src/` may not compute anything the Rust side
  could compute. **Formatting for display is permitted; deciding is not.** See
  [ADR-0004](adr/0004-logic-in-rust.md) for where that line falls in the hard cases.
- **All backend communication goes through the generated `lilybridge` client.** Direct `invoke()`
  calls are forbidden outside the generated transport layer
  ([ADR-0008](adr/0008-lilybridge-boundary.md)).
- No network requests at runtime. No CDN assets, no remote fonts, no remote code
  ([NON-GOALS.md](NON-GOALS.md) §7).

---

## 3. Error-handling contracts

Five rules, cited by number throughout the codebase.

**EH-1 — Errors are values.** Panics indicate bugs in LilyForge. Never bad user input, never a
failing external process, never a malformed source file.

**EH-2 — Context travels with the error.** Every error crossing a crate boundary carries enough
context to be actionable without a debugger.

**EH-3 — No dead ends.** The user never sees an error with no explanation and no next step. A
message that states only what failed is incomplete.

**EH-4 — A failing LilyPond invocation is normal.** It is an expected outcome, modelled as data
(`BuildOutcome`), not an error condition. Users compile broken files constantly; that is what
compiling is for.

**EH-5 — Partial results beat no results.** A source file with syntax errors still yields a tree,
still yields symbols, still yields highlighting. Degradation is graceful and is reported, never
silent.

---

## 4. Logging

- **`tracing` is the only logging facility.** `println!` and `eprintln!` are permitted **only in
  `apps/lilyforge-cli`** for user-facing output, never for diagnostics.
- Levels have fixed meanings:

  | Level | Use for |
  |---|---|
  | `error` | A failure needing the user's attention |
  | `warn` | A recoverable anomaly |
  | `info` | Lifecycle events — startup, project opened, build started |
  | `debug` | Developer-facing flow |
  | `trace` | High-volume detail |

- **Spans carry structured fields, not interpolated strings.** Write
  `debug!(file_id = %id, "parsed")`, not `debug!("parsed {}", id)`. Structured fields are
  filterable; prose is not.
- **Absolute filesystem paths are redacted** in logs that may be shared, per
  [NON-GOALS.md](NON-GOALS.md) §8. A log the user sends us must not disclose their directory
  structure.
- Never log file contents, and never log the text of a score.

---

## 5. Documentation

- **Every public item has a rustdoc comment** explaining what it does, what it guarantees, and when
  it fails. `#![deny(missing_docs)]` enforces presence; review enforces usefulness. A comment
  restating the function name is not documentation.
- **Crate-level docs state the crate's charter and show a working example** that compiles as a doc
  test.
- **Every crate has a `CHANGELOG.md`** in [Keep a Changelog](https://keepachangelog.com/) format.
- **The mdBook under `docs/book/`** is the user- and developer-facing manual; rustdoc is the API
  reference. They link to each other.
- **Terms follow [GLOSSARY.md](GLOSSARY.md), spelled identically.** Where code names a concept the
  glossary defines, it uses the glossary's word.
- Diagrams are **Mermaid embedded in Markdown**, never binary images, so they stay reviewable in
  diffs.
- Markdown lints cleanly under `markdownlint` default rules with line length relaxed to **100**.

---

## 6. Testing

- **Unit tests beside the code**; integration tests in `tests/`; shared fixtures in `lilyfixtures`.
- **Snapshot testing with `insta`** for anything with structured output.
- **Property-based testing with `proptest`** for anything with an algebraic invariant — text
  editing, geometry transforms, incremental parsing. The incremental parser's invariant
  (incremental result ≡ from-scratch result) is verified this way, not by example.
- **Tests requiring a real LilyPond installation are gated** behind a feature or an environment
  check and are **skipped with a clear message**. They are never silently passed, and a skipped
  test is never reported as a passing one.
- A test that asserts on fabricated data asserts nothing. See §8.

---

## 7. Commits and branches

- **[Conventional Commits](https://www.conventionalcommits.org/)** with the crate name as scope:

  ```text
  feat(lilyparse): add mode-stack lexer for markup mode
  fix(lilybuild): kill process tree on Windows cancellation
  docs(000): record ADR-0006 fallback strategy
  ```

  Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `perf`.

- A breaking change is marked `!` after the scope and explained in the body, and requires an ADR.

---

## 8. Prohibited

Absolutely, with no case-by-case exceptions:

- **`todo!()`, `unimplemented!()`, `panic!("not yet")`.**
- **Stub functions returning fabricated values.** A function that returns plausible numbers it did
  not compute is the most damaging thing in this list, because it passes review and is trusted.
- **Mocked behaviour presented as real.** Mocks in tests are fine and expected; a mock reachable
  from the application is not.
- **Commented-out code**, and dead code left "for later". Git remembers.
- **Committing generated artefacts** the build can produce — except where a checked-in generated
  file is deliberate and documented. `lilyparse`'s builtin database is one such case.
- **Claiming a performance property that has not been measured**
  ([ARCHITECTURE.md](ARCHITECTURE.md) §9).
- **Stating a cause in an explanation that the collected data does not support**
  ([VISION.md](VISION.md) §3.3).

---

## 9. Licensing headers

Per [ADR-0010](adr/0010-licensing-split.md):

- Rust and TypeScript source files: `// SPDX-License-Identifier: MIT OR Apache-2.0`; under `apps/`,
  `// SPDX-License-Identifier: GPL-3.0-or-later` (ADR-0015)
- Scheme files under `crates/groblens/probe/`: `;; SPDX-License-Identifier: GPL-3.0-or-later`

**The probe is licensed differently from the crate that contains it.** Check which file you are
editing. See [LICENSING.md](LICENSING.md).

---

## 10. Enforcement map

A rule that exists only as prose above is a review obligation; a rule with an entry in this table is
checked mechanically on every push, and `cargo xtask ci` reproduces the same checks locally.

| Rule | Where it is stated | What enforces it |
|---|---|---|
| Edition 2021, pinned toolchain, MSRV | §1.1 | `rust-toolchain.toml`, `[workspace.package].rust-version`, the `msrv` CI job |
| `#![deny(missing_docs)]`, `#![forbid(unsafe_code)]` (desktop exception in §1.1) | §1.1 | Crate-root attributes **and** `[workspace.lints.rust]`; `clippy -D warnings` in CI |
| Clippy and rustfmt clean | §1.1 | `clippy` and `fmt` CI jobs |
| `anyhow` only in binaries | §1.2 | Review. No crate under `crates/` declares it; adding it there is visible in a manifest diff |
| No `unwrap`/`expect`/`panic` outside tests | §1.4 | `clippy::unwrap_used`, `expect_used`, `panic` denied workspace-wide |
| `--no-default-features` builds | §1.5 | `no-default-features` CI job |
| One version per dependency, declared once | §1.5 | `[workspace.dependencies]`; `bans.multiple-versions` in `deny.toml` |
| Licences and advisories | §1.5 | `deny.toml`, the `deny` CI job |
| Every public item documented | §5 | `missing_docs`; `RUSTDOCFLAGS="-D warnings"` in the `doc` job |
| Feature combinations build and test | §1.5 | The `features` matrix job: nothing, each feature alone, and all of them |
| A position conversion always names its encoding | [POSITION-ENCODING.md](POSITION-ENCODING.md) §5 | Review. `lilycore::text` offers no function that omits the argument, so the rule is enforced by the absence of an alternative |
| Every crate has a `CHANGELOG.md` | §5 | Review |
| The mdBook builds | §5 | `mdbook build docs/book` in the `doc` job |
| No `todo!()`, `unimplemented!()`, `dbg!()` | §8 | `clippy::todo`, `unimplemented`, `dbg_macro` denied |
| SPDX header on every source file | §9 | Review |
| Dependency direction, no cycles, `lilyparse` ↛ `lilybuild` | [ARCHITECTURE.md](ARCHITECTURE.md) §2.1 | `layers.toml` and `cargo xtask check-layers`; the `layers` CI job |
| `lilyfixtures` reaches no shipped artefact | [ARCHITECTURE.md](ARCHITECTURE.md) §§2.1(6), 12.3 | `layers.toml`'s one `[[permitted]]` rule, whose `requires_optional` condition `check-layers` evaluates against the real manifests |
| No crate names a version, **including for our own crates** | [DEPENDENCIES.md](DEPENDENCIES.md) §1(1) | `[workspace.dependencies]`; `wildcards = "deny"` with `allow-wildcard-paths = false` in `deny.toml` |
| Every fixture's declared outcome is the real one | `fixtures/README.md` §4 | `lilyforge fixtures verify`, and the gated `every_declared_expectation_holds_against_a_real_lilypond` |
| A test needing LilyPond is skipped visibly, never silently | §6 | `lilyfixtures::require_lilypond`, which writes to standard error on every skip |

Rules with **Review** in the right-hand column are not yet mechanised. That is stated rather than
hidden: an unmechanised rule is one that will eventually be broken.

### 10.1 The denied lint set

Declared once in `[workspace.lints]` in the root `Cargo.toml` and inherited by every unit with
`lints.workspace = true`. No crate declares its own lint set — Cargo refuses to mix
`lints.workspace = true` with per-package overrides, so a `[lints.clippy]` table in a crate
manifest would silently drop the whole inherited policy.

**Denied** (`rust`): `unsafe_code`, `missing_docs`, `missing_debug_implementations`,
`unreachable_pub`, `unused_qualifications`, and the `rust_2018_idioms` group.
**Warned** (`rust`): `trivial_casts`, `trivial_numeric_casts`.

**Denied** (`clippy`): `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`,
`dbg_macro`, `print_stdout`, `print_stderr`, `undocumented_unsafe_blocks`, `missing_panics_doc`,
`missing_errors_doc`.
**Warned** (`clippy`): the `pedantic` and `cargo` groups. CI runs with `-D warnings`, so in
practice these are denied too; they are declared as warnings so that a local `cargo check` during
development is not blocked by a pedantic lint on unfinished code.

Two documented exceptions to the group settings, both in the root manifest with a comment:

- `clippy::multiple_crate_versions` is **allowed**, because duplication is a property of the
  resolved graph rather than of any crate's source, and `deny.toml`'s `bans` section is where it
  is actually adjudicated. Left on, it would make every crate warn about a decision none of them
  can take.
- `doc-valid-idents` in `clippy.toml` adds `LilyPond` and `LilyForge`, because
  `clippy::doc_markdown` flags them as identifiers needing backticks. They are the names of
  programs written in prose, and backticking them would be wrong.

### 10.2 The carve-outs

Three, all narrow, all as crate-root or module-level `#![allow(...)]` with a comment naming the
convention that permits them. There are no others.

1. **Test code** — `unwrap_used`, `expect_used` and `panic` are legitimate in tests (§1.4). The
   mechanism is an inner attribute on the `#[cfg(test)]` module:

   ```rust
   #[cfg(test)]
   mod tests {
       #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
       // ...
   }
   ```

   **Never a crate-wide relaxation**, and never `#![cfg_attr(test, allow(...))]` at the crate
   root: that form also relaxes the lint for the non-test code of the crate whenever it is
   compiled for testing. Every crate applies it identically.

   A file under `tests/` or `benches/` is compiled as a crate of its own containing nothing but
   test or benchmark code, so there the same allowance is written as a **crate-level** inner
   attribute at the top of the file, with the same comment. That is the same carve-out, not a
   fourth one: the scope is still exactly the code that is not shipped.

2. **`apps/lilyforge-cli`** — `clippy::print_stdout` is allowed at the crate root, because this is
   the one crate whose output *is* the product (§4). The prohibition it lifts exists to stop
   diagnostics being written to the console instead of through `tracing`, and that remains in
   force: user-facing output is permitted, logging by `println!` is not.

3. **`xtask::report`** — `clippy::print_stdout` and `print_stderr` are allowed in that one module,
   which is the only place `xtask` writes to the terminal. Build tooling a contributor runs by hand
   should not need a `tracing` subscriber configured before it can say what it is doing, and
   confining the allowance to a single module keeps the rest of `xtask` under the full policy.
   `apps/lilyls-server` takes **no** carve-out: its startup banner is written to stderr through
   `std::io::Write`, because its stdout carries the LSP framing.

   **`lilyfixtures` takes no carve-out either**. Its gate must *print* when it skips a test — §6 requires it, and a test binary has no `tracing` subscriber to route it through
   — so it writes to standard error through `std::io::Write`, by the same mechanism and for the same
   reason. That is not a fourth exception; it is the absence of one.

### 10.3 SPDX headers as applied

Per §9:

- Rust sources — `// SPDX-License-Identifier: MIT OR Apache-2.0`, the **first line** of the file,
  above the crate-level documentation.
- Configuration files that accept `#` comments (`Cargo.toml`, `deny.toml`, `layers.toml`,
  `rust-toolchain.toml`, `rustfmt.toml`, `clippy.toml`, `.cargo/config.toml`, `.editorconfig`,
  the CI workflow, `book.toml`) — the same identifier as a `#` comment on the first line.
- `.gitignore` and Markdown carry no header: the first is not a work of authorship and the second
  is covered by the repository-wide licence.
- The LilyPond files under `crates/groblens/probe/` and `crates/lilyplay/performer/` —
  `% SPDX-License-Identifier: GPL-3.0-or-later`, written by the generator that produces them. See
  [LICENSING.md](LICENSING.md).
