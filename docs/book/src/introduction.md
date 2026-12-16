# Introduction

**LilyForge is an open-source ecosystem of libraries, services and applications for
[GNU LilyPond](https://lilypond.org/) — not merely an IDE.** Its purpose is to make LilyPond's
engraving process observable, explicable and controllable: a real parser for the language, a real
build pipeline, a real model of graphical objects and geometry, and a real engine for explaining
why the engraver did what it did.

## Where the project stands

**Pre-alpha, and under construction.** What exists: the foundations, the project model, the build
pipeline, the parser, the language server, the Rust↔TypeScript bridge, grob observability, the
explanation engine, and the whole desktop IDE — with its authoring and proofreading tools, the
documentation browser, expressive MIDI playback, data recovery, and measured performance and
reliability — qualified on macOS, Windows and Linux. What does not exist yet: installers, signed
builds, an update channel and a public beta; packaging and distribution come next.
[`docs/ROADMAP.md`](https://github.com/LilyForge/LilyForge/blob/main/docs/ROADMAP.md) records where the
project stands in detail.

What that means for this manual: **the user guide describes software that runs today**, but there
is **no installable release yet**. Everything in it is reachable by building from source, which
[Getting started](getting-started.md) explains. What that means for the software: the ecosystem is
feature-complete for its first phase of work and has never been packaged, signed or distributed —
so treat it as a thing to build and try, not a thing to typeset a concert programme with.

Where a chapter documents a limit — a probe that cannot yet resolve a grob's extent, an end-to-end
suite that has been written but never run on this platform — it says so in those words. A manual
that describes intentions as if they were behaviour is worse than no manual.

## What exists

| Layer | Units |
|---|---|
| Foundations | `lilycore`, `lilytool`, `lilyfixtures` |
| Domain | `lilyproject`, `lilybuild`, `lilyplay`, `lilyparse` |
| Services | `lilyls`, `groblens`, `grobtrace` |
| Boundary | `lilybridge` (plus its generated TypeScript client, `packages/lilybridge-client`) |
| Applications | `lilyforge` (desktop IDE), `lilyforge` (CLI), `lilyls-server` (standalone LSP server) |

The two things named `lilyforge` are the desktop application at `apps/lilyforge` and the headless
command at `apps/lilyforge-cli`; the command a user types is `lilyforge`, and the desktop binary is
`lilyforge-desktop` on disk. Every capability of the IDE has a command-line equivalent, by rule —
see [The command line](user-guide/command-line.md) and
[ADR-0004](https://github.com/LilyForge/LilyForge/blob/main/docs/adr/0004-logic-in-rust.md), which is
where that rule comes from.

## How the documentation is organised

| Where | What it is |
|---|---|
| This book | The user- and developer-facing manual: how to use it, and how it is built |
| rustdoc | The API reference for the eleven crates — see [API reference](api-reference.md) |
| [`docs/`](https://github.com/LilyForge/LilyForge/tree/main/docs) | The normative record: vision, architecture, conventions, ADRs, and one reference document per subsystem |

The three link to each other rather than duplicating each other. When this book and a document
under `docs/` disagree, `docs/` is right and this book has a defect.
