# Using LilyForge from another editor

The desktop IDE is one application built on LilyForge's language service — not the only way to use
it. `lilyls-server` speaks LSP 3.17 over stdio, needs no Node toolchain, and gives any LSP-capable
editor the same analysis the IDE's editor uses, because it is the same code.

## Building and pointing your editor at it

```bash
cargo build --release --package lilyls-server
```

The binary lands at `target/release/lilyls-server`. It takes its input on stdin and writes LSP
traffic to stdout; logs go to standard error, never to stdout, so nothing can corrupt the protocol
stream. Put it on your `PATH` or name it by absolute path in your editor's configuration.

Reference configurations for five editors live in
[`examples/editors/`](https://github.com/LilyForge/LilyForge/tree/main/examples/editors), one directory
each for Neovim, Helix, Emacs (both `eglot` and `lsp-mode`), VS Code and Kate, with install steps in
that directory's own README.

**Each config was tested against the real binary**, scripted wherever the editor has a headless or
batch mode — with one honestly-stated exception: Kate has no headless mode, and its config is
written from KDE's published LSP-client schema without an end-to-end run.
[`docs/EDITORS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/EDITORS.md) is the record of
that testing, including the two real bugs it caught.

VS Code is the one editor that needs an extension in the middle: it has no built-in generic LSP
client, and LilyForge does not ship a VS Code extension of its own. The reference config uses a
generic-LSP-client extension.

## What you get

Everything `lilyls` implements, which is the whole of the standard language service:

- diagnostics as you type, from the same parser and analysis the CLI's `lilyforge check` uses;
- completion for commands, markup functions and context-appropriate music syntax;
- hover documentation, signature help and inlay hints;
- go to definition, find references and document/workspace symbols, across `\include` boundaries;
- rename and code actions, applied as one atomic workspace edit;
- semantic tokens, folding ranges, selection ranges and document links;
- formatting, of a whole file or a selection, from the same canonical formatter `lilyforge fmt`
  runs.

## What you do not get

The features that need a real compiled score — the Grob Inspector, provenance, the Override
Generator, the collision and spacing debugger — are not part of the LSP surface, because LSP has no
vocabulary for them. Two of them are exposed as extensions in the `lilyforge/*` namespace
(`lilyforge/buildStatus` and `lilyforge/pointAndClick`), which a client may use if it wants to, and
which every other client ignores safely: a server extension is never required for correct
behaviour, only for extra behaviour. See
[`docs/LSP-EXTENSIONS.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/LSP-EXTENSIONS.md) for
the degradation contract and the versioning rules.

For the rest, use the [command line](command-line.md) alongside your editor: `lilyforge build`,
`lilyforge grob why`, `lilyforge grob override` and the collision, spacing and explanation commands
all work headlessly, with `--json` when you want to script them.
