# `lilyforge-cli`: the CLI, and the rule it enforces

`apps/lilyforge-cli` builds the binary a user types as `lilyforge`; the package is named differently
from the command because what a package contains and what a user types are different questions.

## Why this binary is an architectural mechanism, not a convenience

[ADR-0004](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0004-logic-in-rust.md) says every
decision lives in Rust and the GUI owns presentation only. That is easy to state and hard to keep —
so `docs/ARCHITECTURE.md` §3.13 makes this binary the enforcement mechanism:

> **A feature that cannot be driven from the CLI has logic in the GUI, and that is a defect.**

A capability with no subcommand is a capability that has not been *proved* to live in Rust. This is
why `lilyforge grob why`, `grob override`, `grob collisions`, `grob eval` and `search` all exist:
not because a musician was expected to want them in a terminal, but because their existence is the
proof that the IDE's panels are drawing data rather than computing it.

## Adding a command

Four places, all of them required:

1. **A module under `src/cmd/`**, and one variant of `Commands`.
2. **Its response types in `src/json.rs`** — as `serde` types, never `serde_json::json!` literals.
   The JSON shape is part of the contract: written as a type it is declared once, checked by the
   compiler, parsed back by the integration tests, and — this actually happened — reused by
   `lilybridge` as its wire DTOs instead of being defined a second time.
3. **A section in `docs/CLI.md`** §4, with the flags and the JSON shape.
4. **Any new exit code**, in `src/exit.rs` *and* in `docs/CLI.md` §3. The `--help` epilogue is
   generated from that enum, so the two cannot drift.

## The two output contracts, and how they are kept

`src/output.rs` owns the duality. `Output` has separate methods for the answer and for everything
else, and every human-only method is a **no-op in JSON mode** — so a command cannot break the
contract by forgetting, only by writing to `std::io::stdout` directly, which nothing does. An
integration test asserts the single-JSON-document rule on every command that has a document.

The one documented exception is `build --watch --json`, which has more than one answer to give and
streams newline-delimited JSON, one compact document per rebuild.

Colour follows [no-color.org](https://no-color.org): only when stdout is a terminal, never with
`--no-color`, and never when `NO_COLOR` is *present* whatever its value.

## Exit codes

`src/exit.rs` defines them once. The distinction the table exists for is `1` versus `4`: *LilyForge
broke* versus *your score has errors*. Collapsing the two — which any single non-zero code does —
makes every CI pipeline treat a compiler diagnostic as an infrastructure failure, or the reverse.

The codes beyond `4` are `5` (a `grob diff` policy violation), `6` (an incomplete analysis), `7` (a
Scheme evaluation refused by the trust policy) and `8` (an evaluation timeout), each following the
same rule: a distinct outcome a script must be able to branch on gets a distinct code.

## Startup order, and the 50 ms `--help` budget

`lilyforge --help` has a 50 ms budget, and resolving configuration files, installing a `tracing`
subscriber and discovering LilyPond each cost more than the whole of it. Hence the order in
`main.rs`:

1. **`clap` parses** — `--help` and a usage error finish here, having opened nothing.
2. **Configuration**, from the files that exist and the flags that were given.
3. **Observability**, from the two together.
4. **The signal handler**, so Ctrl-C covers all of the actual work.
5. **The command**, which discovers a toolchain only if it needs one.

There is a `tokio` runtime here, and it is not for concurrency: `lilytool` is deliberately
synchronous so that a crate wanting only a parser does not inherit `tokio`. The runtime exists for
**signal handling** — the handler is a task, the command is a `spawn_blocking`, and the handler
cancels the token the command is watching. That is also why blocking calls are permitted in this
crate and not on the executor.

## The `fixtures` feature

`lilyforge fixtures list|verify` needs `lilyfixtures` at run time, and `docs/ARCHITECTURE.md`
§2.1(6) says test support appears only under `[dev-dependencies]`. The reconciliation is a
**non-default optional feature**: a plain `cargo build` produces a binary with no fixture code in it
at all, and the corpus is located relative to the workspace root, so the command is only meaningful
inside a checkout anyway. `layers.toml` permits the edge on exactly those terms, with
`requires_optional = true` — the moment the dependency stops being optional, `cargo xtask
check-layers` refuses it again.

## Testing

`tests/cli.rs` drives the real binary: the single-JSON-document rule per command, the exit codes,
and the behaviour when no LilyPond is installed. Commands that need a toolchain skip with a clear
message rather than failing or silently passing.

`docs/CLI.md` is the reference for everything this page does not repeat.
