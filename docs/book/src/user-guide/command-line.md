# The command line

`lilyforge` is the headless interface to everything LilyForge can do. It is not a companion utility
to the IDE: **every capability the IDE has, the command line has too**, by rule. A feature that
could not be driven from a terminal would mean logic had leaked into the interface, which the
architecture forbids — so the CLI is where that rule is enforced, and the two can never disagree
about your score.

Until there is a release, run it from a checkout:

```bash
cargo run --bin lilyforge -- build score.ly
```

## Two output contracts

**Standard output carries the answer.** With `--json`, that is exactly one JSON document and
nothing else — no banner, no progress line, no trailing blank line — so a pipeline into `jq` works
and keeps working.

**Standard error carries everything else**: logs, progress, diagnostics, and the advice printed
when no LilyPond installation can be found.

There is exactly one documented exception. `lilyforge build --watch --json` has more than one
answer to give, so it streams newline-delimited JSON: one compact document per line, one line per
rebuild, for as long as it runs.

## Exit codes

A script has to be able to tell *LilyForge broke* from *your score has errors*, because the two
call for opposite responses.

| Code | Meaning |
|---|---|
| `0` | Success |
| `1` | LilyForge failed |
| `2` | The command line was not valid |
| `3` | No suitable LilyPond installation was found |
| `4` | The operation produced errors in your input |
| `5` | `grob diff` found a change violating the supplied policy |
| `6` | An analysis was incomplete as a whole result |
| `7` | `grob eval` was refused by the trust policy |
| `8` | `grob eval` exceeded its timeout |
| `130` | Cancelled by a signal |

## The commands

| Command | What it does |
|---|---|
| `toolchain` | Find, identify and probe the LilyPond installations on this machine |
| `config` | Show the effective configuration and which layer set each value |
| `project` | `init`, `new`, `templates`, `info`, `files`, `includes`, `metadata` — the project model |
| `build` | Compile a score, with profiles, watch mode, caching and a trust policy |
| `convert` | Run LilyPond's own `convert-ly` over a project |
| `fmt` | The canonical formatter — whole file, a range, `--check` or `--write` |
| `check` | Parse and analyse without compiling; diagnostics only |
| `search` | Regex search and replace across a project, with `--undo` |
| `grob inspect` / `grob query` | What objects a build produced, and their detail |
| `grob why` | The provenance chain for one property of one grob |
| `grob override` | Generate a minimal, scoped edit, optionally `--verify` |
| `grob collisions` | Collision analysis over a build's geometry |
| `grob spacing` | Column spacing and break analysis |
| `grob explain` | The evidence-bound explanation engine |
| `grob eval` | Evaluate a Scheme expression in a dedicated, trust-gated process |
| `grob diff` | Compare two builds geometrically, against a policy |

Useful global options: `--json`, `--lilypond <PATH>` to pin an installation, `--config <PATH>` to
add a highest-precedence configuration layer, `-v`/`-q` for log level, and `--no-color` (the
`NO_COLOR` environment variable is honoured too, by its presence alone).

[`docs/CLI.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/CLI.md) is the reference: every
flag, every `--json` shape, and the rule that any new capability arrives with its subcommand and
its entry in that document.

## The other two binaries

- **`lilyls-server`** — the standalone language server, for your own editor. See
  [Using LilyForge from another editor](editors.md).
- **`lilyforge-desktop`** — the desktop IDE's binary. The name differs from the command you type
  precisely because `lilyforge` is already this CLI's.
