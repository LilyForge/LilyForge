# Getting started

**There is no installer yet.** Packaging, signing and distribution are still ahead; until then,
LilyForge is run from a source checkout. This chapter takes you from a clean machine to a running
score, a running IDE, or both.

## What you need

| Component | Version | Needed for |
|---|---|---|
| Rust | 1.94.0 | Everything. `rust-toolchain.toml` pins it, so `rustup` fetches the right compiler on the first build. |
| GNU LilyPond | 2.24 or later (2.26 recommended) | Every command that actually compiles a score, and every grob or provenance feature. Never bundled — LilyForge finds the one you installed. |
| Node.js | 25 or later | The desktop IDE only. The Rust workspace, the CLI and the language server build with no Node at all. |

Install LilyPond from [lilypond.org](https://lilypond.org/) or your platform's package manager.
LilyForge does not ship a copy, does not download one, and does not work around a missing one: a
command that needs LilyPond and cannot find one exits with code `3` and prints where it looked.

## Build the workspace

```bash
git clone https://github.com/LilyForge/LilyForge.git
```

```bash
cd LilyForge && cargo build --workspace
```

That produces every Rust unit, including the CLI (`target/debug/lilyforge`), the standalone
language server (`target/debug/lilyls-server`) and the desktop application's Rust half. See
[Building LilyForge](developer-guide/building.md) for the full set of development commands.

## Check that LilyPond was found

```bash
cargo run --bin lilyforge -- toolchain list
```

Each installation is reported with its version and the capabilities LilyForge probed for by asking
the binary itself — never by consulting a version-number table. If nothing is found, the command
says where it searched and how to point it at an installation explicitly with `--lilypond`.

## Compile your first score

```bash
cargo run --bin lilyforge -- project new my-piece --template solo --title "Study" --composer "A. Composer"
```

The templates are `solo`, `piano`, `quartet`, `satb`, `leadsheet` and `orchestral`; each is a real,
compiling score, not a fragment.

```bash
cargo run --bin lilyforge -- build my-piece
```

The build reports LilyPond's own phases as it runs, then the artifacts it produced. Add `--watch`
to rebuild on every save, `--json` for one machine-readable document on standard output, or
`--profile preview` to use the preview profile instead of the default one. The
[command line](user-guide/command-line.md) chapter covers the rest.

## Run the desktop IDE

The IDE needs Node in addition to Rust, and on Linux the WebKitGTK development packages Tauri
itself requires.

```bash
cd apps/lilyforge && npm install
```

```bash
npm run tauri -- dev
```

The first launch has no project open and offers to open a folder or a single `.ly` file; from
there, [Editing](user-guide/editing.md) is the place to continue. A frontend-only session —
`npm run dev`, a plain browser, no Tauri backend — is also useful for working on layout and
theming: every bridge call degrades to its honest error state rather than pretending to have data.

## Use it from your own editor

If you would rather keep your editor, `lilyls-server` speaks LSP over stdio and needs neither the
IDE nor Node:

```bash
cargo build --release --package lilyls-server
```

Point your editor at `target/release/lilyls-server`;
[Using LilyForge from another editor](user-guide/editors.md) has the tested configurations.

## Where to go next

- [User guide](user-guide/index.md) — what the application does, feature by feature.
- [Developer guide](developer-guide/index.md) — how the workspace is laid out and how to change it.
- [`docs/ROADMAP.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ROADMAP.md) — what is
  implemented, what is next, and the risks that are still open.
