# Developer guide

How to build LilyForge, how the workspace is laid out, how each crate actually works, and how to
change any of it. The [contributing guide](https://github.com/LilyForge/LilyForge/blob/main/CONTRIBUTING.md)
is the shorter entry point; this section is the detail.

Every chapter here documents code that exists. Where a chapter describes a limit — a probe read
that had to be dropped, a suite that cannot run on this platform — that limit is real and current.

## The map

**Start here**

- [Building LilyForge](building.md) — prerequisites, the commands, `cargo xtask` in full.
- [Workspace layout](workspace-layout.md) — the members, the ranks, and which mechanism enforces
  which rule.
- [Testing across the workspace](testing.md) — which suite proves what, and what nothing proves yet.

**The crates, roughly bottom-up**

- [`lilycore`](lilycore.md) — diagnostics, spans, the VFS, configuration, tracing.
- [Toolchain discovery and the fixture corpus](toolchain-and-fixtures.md) — `lilytool` and
  `lilyfixtures`.
- [`lilyproject`](lilyproject.md) — projects, the include graph, templates.
- [`lilybuild`](lilybuild.md) — the cache, the scheduler, watch mode, point and click.
- [`lilyparse`](lilyparse.md) — the mode stack, the lossless tree, the parser, the query engine.
- [`lilyls`](lilyls.md) and [`lilyls-server`](lilyls-server.md) — the language service and its
  transport.
- [`lilybridge`](lilybridge.md) — the one Rust↔TypeScript boundary.
- [`groblens`](groblens.md) — the Scheme probe, the manifest, the geometry engine.
- [`grobtrace`](grobtrace.md) — provenance, overrides, collisions, spacing, Scheme, explanation.

**The applications**

- [`lilyforge`](lilyforge.md) — the desktop shell, and how to add a panel, a command or a setting.
- [`lilyforge-cli`](lilyforge-cli.md) — the CLI, and the architectural rule it enforces.

**The two end-to-end walkthroughs**

- [Point-and-click, end to end](point-and-click.md) — a click becomes a source position.
- [Click → provenance → override, end to end](click-to-provenance.md) — a click becomes an
  explanation and then an edit.

**How the project is developed**

- [The RFC process](rfc-process.md) — how an architectural change is proposed.
