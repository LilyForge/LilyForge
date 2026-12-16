# `lilyforge-cli`

> **Applications layer** of the [LilyForge](../../README.md) ecosystem · **Status**: implemented,
> with a subcommand for every capability · **Binary**: `lilyforge`

Owns a command-line surface over every crate, with human-readable and `--json` output and normalised
exit codes. It is the enforcement mechanism for [ADR-0004](../../docs/adr/0004-logic-in-rust.md):
every capability the ecosystem has is exposed here headlessly, as a subcommand. **A feature that
cannot be driven from the CLI has logic in the GUI, and that is a defect.**

**[docs/CLI.md](../../docs/CLI.md) is the reference** — every option, every command, every JSON
shape and the exit-code table. This file is about the crate.

The dependency rules that constrain this crate are defined in
[docs/ARCHITECTURE.md](../../docs/ARCHITECTURE.md) §2.1 and enforced in CI by
`cargo xtask check-layers`.

## Building and running

```bash
cargo run --bin lilyforge -- toolchain list
cargo run --bin lilyforge --features fixtures -- fixtures verify
```

The package is `lilyforge-cli`; the binary is `lilyforge`, because what a package contains and what
a user types are different questions.

## Modules

| Module | Owns |
|---|---|
| `main` | Argument parsing, startup order, signal handling, exit-code mapping |
| `ctx` | `Context`: configuration, output, cancellation, and the lazily discovered registry |
| `output` | The human/JSON duality, and colour |
| `json` | The declared shapes of `--json` output, as `serde` types |
| `exit` | `Exit`, the exit-code policy, defined once |
| `cmd/` | One module per command group |

## Adding a command group

**One module and one variant of `Commands`.** No registration table, no dispatch map, no trait to
implement. The compiler's exhaustiveness check on the `match` in `cmd::dispatch` makes forgetting
the second half impossible.

That matters because every capability adds a group or more (`toolchain`, `config`, `project`,
`build`, `convert`, `grob`, `docs`, `snippet`, `transform`, `playback`, and `fixtures` behind its
feature, among others), and any structure with more than two places to touch will be got wrong by at
least one of them.

Alongside the module, a change adding a group adds its response types to `json.rs` — as `serde`
types and never as `json!` literals — a section in [docs/CLI.md](../../docs/CLI.md), and any new
exit code in `exit.rs` **and** in that document's table.

## Four properties worth knowing

**Standard output carries only the answer.** With `--json`, exactly one document and nothing else:
no banner, no progress, not a blank line. Everything else — diagnostics, `tracing`, the installation
advice, the usage message — goes to standard error. An integration test asserts this on every
command that has a document.

**Exit `1` and exit `4` are different things.** "LilyForge broke" and "your score has errors" demand
opposite responses, and a script has to be able to tell them apart. This is the reason the exit-code
table exists.

**Nothing happens until it is needed.** `clap` parses first; configuration and logging are set up
only once parsing has established that a command will run; a toolchain is discovered only by the
commands that need one. `lilyforge --help` reads no files and opens nothing, which is how it keeps
to 50 ms.

**Cancellation is cooperative, then not.** The first Ctrl-C cancels the root token: in-flight work
sees it, kills its child processes, unwinds, and the process exits `130` having cleaned up. A second
signal terminates immediately, because a user pressing Ctrl-C twice has said the first did not work.

## The `fixtures` feature

Off by default. It adds the `fixtures` command group and, with it, the workspace's only optional
dependency on `lilyfixtures` — which is test support and would otherwise be refused by `cargo xtask
check-layers`. A plain `cargo build` produces a binary with none of it in.

The full reasoning is in `layers.toml` and in [docs/CLI.md](../../docs/CLI.md) §4.4. The short
version: the corpus is located relative to the workspace root, so the command is only meaningful
inside a checkout, which is exactly when a contributor turns the feature on.

## Why there is a `tokio` runtime

`lilytool` is synchronous by design — it sits beneath `lilyparse`, which must not carry an async
runtime into the dependency closure of anyone who wants only a parser. The runtime here exists for
the **signal handling**: the handler is a task, the command is a `spawn_blocking`, and the handler
cancels the token the command is watching. `macros` and `rt-multi-thread` serve that; `process` and
`time` are `lilybuild`'s process manager's; `signal` is Ctrl-C handling.

## Measured performance

Same machine as [`lilytool`](../../crates/lilytool/README.md): Apple M3 Max, 16 cores, 64 GB, macOS
14.8.7, release profile. Whole-process wall time, mean of repeated invocations.

| Operation | Target | Measured |
|---|---|---|
| `lilyforge --help` | < 50 ms | **18.4 ms** |
| `lilyforge toolchain list`, warm cache | < 50 ms | **3.0 ms** |
| `lilyforge toolchain list`, cold cache | < 500 ms | **154 ms** |

## The lint carve-out

This is the one crate [CONVENTIONS.md](../../docs/CONVENTIONS.md) §4 permits `println!` in, because
its output *is* the product. The allowance is a crate-root `#![allow(clippy::print_stdout)]` in
`src/main.rs` with a comment naming the convention that grants it. `print_stderr` is **not**
allowed: diagnostics still go through `tracing`, and the few direct writes to standard error go
through `std::io::Write`, which is the mechanism §10.2 already names for `apps/lilyls-server`.

## API reference

```bash
cargo doc --package lilyforge-cli --no-deps --open
```
