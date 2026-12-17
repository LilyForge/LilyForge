# Contributing to LilyForge

> **Purpose**: explain how work happens in this repository and how to take part.
> **Audience**: anyone considering a contribution.

Thank you for looking. LilyForge is preparing its first beta, so please read the section on how work
is planned before opening a large pull request.

## Before anything else

- **[docs/GLOSSARY.md](docs/GLOSSARY.md)** — the vocabulary. Written to be read by engineers who
  have never seen LilyPond, and every other document assumes it.
- **[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)** — the components and the rules between them.
- **[docs/CONVENTIONS.md](docs/CONVENTIONS.md)** — binding rules for code, tests, docs and commits.
- **[docs/adr/](docs/adr/README.md)** — the decisions, with their alternatives and their costs. If
  you disagree with one, the ADR tells you what reasoning to argue against.
- **[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)** — expected conduct, which applies to everyone.

## How to build

**The Rust workspace builds with Rust alone**, from a clean checkout with nothing else installed.
`rust-toolchain.toml` pins the compiler, so `rustup` fetches the right one on the first build — do
not install a toolchain by hand.

| Component | Version | Needed for |
|---|---|---|
| Rust | 1.94.0 | Everything |
| `cargo-deny` | any recent | The `deny` stage — `cargo install cargo-deny --locked` |
| `mdbook` | any recent | The manual — `cargo install mdbook --locked` |
| GNU LilyPond | 2.24 or later (2.26 recommended) | Every integration test that compiles a score, and every grob/provenance/collision feature |
| Node.js | 25 or later | `apps/lilyforge`'s frontend, `packages/lilybridge-client`, and the `e2e/` suite |
| `tauri-driver` | any recent | The `e2e/` suite only, on Linux or Windows — `cargo install tauri-driver --locked` |

LilyPond is **not bundled** and must be installed separately. Tests that need it are skipped with a
clear message when it is absent — never silently passed.

```bash
cargo build --workspace
```

```bash
cargo test --workspace --all-features
```

Before opening a pull request, run the whole pipeline the way CI runs it. This is the same set of
stages as `.github/workflows/ci.yml`, in the same order, and it stops at the first failure:

```bash
cargo xtask ci
```

Add `--keep-going` to see every failing stage instead of the first, or `--skip-external-tools` to
omit the stages needing `cargo-deny` and `mdbook`. The individual commands are also available:
`cargo xtask fmt`, `cargo xtask docs`, `cargo xtask check-layers`.

**`cargo xtask check-layers` deserves a note.** It enforces the dependency rules of
[docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) §2.1 against the real graph, using the policy in
`layers.toml`. If it rejects a dependency you were about to add, the message carries the reasoning
— read it before changing `layers.toml`, which is almost never the right fix.

See [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md) before adding any third-party crate.

**A plain `cargo check --workspace` rewrites a committed file.** Building
`apps/lilyforge/src-tauri` regenerates `apps/lilyforge/src-tauri/gen/schemas/`, and those files are
committed as produced **with the `e2e` feature on** — that feature is what adds the
`wdio-webdriver` permission namespace the `e2e/` suite's ACL needs. A build without it drops that
namespace and leaves the three schema files modified in your working tree. Do not commit that: it
is not a change to review, it is the E2E automation permission disappearing. Either build
`apps/lilyforge/src-tauri` with `--features e2e`, or run `git checkout --
apps/lilyforge/src-tauri/gen/schemas/` afterwards.

## How work is planned

[docs/ROADMAP.md](docs/ROADMAP.md) summarises where the project stands. From the first beta to 1.0
no new feature area is added, and a change that breaks a contract in
[docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) needs the steps its §7 lists.

1. **Open an issue before starting a large contribution**, so we can work out where it fits.
2. **Work that fits what already exists is straightforward**: bug fixes, test coverage,
   documentation improvements, platform fixes, performance work backed by measurement.
3. **Work that changes the plan needs an RFC.** New components, changed architecture, or altered
   scope go through the RFC process rather than arriving as a pull request.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/), with the crate name as scope:

```text
feat(lilyparse): add mode-stack lexer for markup mode
fix(lilybuild): kill process tree on Windows cancellation
docs(glossary): correct the textedit URI field description
```

Types: `feat`, `fix`, `docs`, `refactor`, `test`, `chore`, `perf`. A breaking change is marked with
`!` after the scope, explained in the body, and requires an ADR.

## Pull requests

- **One coherent change per pull request.** A refactor bundled with a feature is two pull requests.
- **Explain why, not only what.** The diff shows what changed; the description should say what
  problem it solves and what alternatives you rejected.
- **Tests are part of the change**, not a follow-up. New behaviour gets tests; a bug fix gets a
  test that fails without it.
- **Documentation is part of the change** too: rustdoc for public items, the crate `CHANGELOG.md`,
  and the mdBook where user-facing behaviour changed
  ([docs/CONVENTIONS.md](docs/CONVENTIONS.md) §5).
- **CI must be green.** Formatting, clippy with warnings denied, tests, `cargo deny` and doc builds.

## What reviewers will check

Beyond correctness, in roughly this order of severity:

1. **Nothing is simulated.** No `todo!()`, no `unimplemented!()`, no stub returning a plausible
   value, no mock reachable from the application, no commented-out code
   ([docs/CONVENTIONS.md](docs/CONVENTIONS.md) §8). A stub that returns invented numbers is the
   most damaging thing you can add to this codebase, because it survives review and is then
   trusted.
2. **No claim without evidence.** No performance property that has not been measured; no
   explanation stating a cause the collected data does not support.
3. **Dependency direction.** A crate depends only on its own layer or below
   ([docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) §2.1). In particular `lilyparse` must not depend
   on `lilybuild`.
4. **No domain logic in the frontend.** If a feature works in the IDE but has no
   `apps/lilyforge-cli` subcommand, logic has leaked into the GUI
   ([ADR-0004](docs/adr/0004-logic-in-rust.md)).
5. **Typed errors, no stray panics.** No `unwrap()` or `expect()` outside tests except where an
   invariant is proven immediately above and documented on the same line.
6. **Glossary terms are used as defined**, spelled identically.
7. **Public items are documented** in a way that says what they guarantee and when they fail.

Review is about the code. Disagreement is expected and welcome; contempt is not.

## Proposing an architectural change

If your idea changes the architecture, the scope, or a decision recorded in an ADR:

1. **Open an issue** describing the problem first. Sometimes there is an answer already.
2. **Write an RFC** if the issue does not settle it. The RFC template and process do not exist yet;
   until they do, a well-argued issue serves the same purpose. State the problem, at least two
   genuine alternatives, and the costs of your preferred option — the same standard the ADRs are
   held to.
3. **An accepted RFC produces an ADR**, and, where it is work to be carried out, a place in the
   development plan.

**ADRs are immutable once accepted.** A decision is changed by writing a new ADR that supersedes
the old one, never by editing the old one; see [docs/adr/README.md](docs/adr/README.md).

## Licensing — read this before touching `groblens` or `lilyplay`

A contribution is licensed under the terms of the files it changes, per [LICENSE](LICENSE):
`GPL-3.0-or-later` under `apps/`, `MIT OR Apache-2.0` for the library crates, the generated client
and the tooling.

**With one exception.** The Scheme files under `crates/groblens/probe/` and
`crates/lilyplay/performer/` are licensed **`GPL-3.0-or-later`**, because they execute inside
LilyPond's own Guile interpreter against LilyPond's internal API.

This means those two crates have **mixed licensing inside a single crate directory**: their Rust
source is permissive and that subdirectory is not. Check the SPDX header of the file you
are editing. The reasoning is in [docs/LICENSING.md](docs/LICENSING.md) and
[ADR-0010](docs/adr/0010-licensing-split.md).

## Reporting bugs

Open an issue and choose the form that fits. [docs/SUPPORT.md](docs/SUPPORT.md) says what makes a
report useful, what not to attach, and how it is handled.

**Please do not attach scores you are not free to share.** A minimal reproduction is more useful
anyway.

**Never report a vulnerability in a public issue.** [SECURITY.md](SECURITY.md) gives the private route.

## Questions

Open an issue. A question that was hard to answer is usually a documentation bug, and telling us
about it is a contribution.
