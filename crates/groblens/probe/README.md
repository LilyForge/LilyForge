# `crates/groblens/probe/` — licensing

**The files in this directory are licensed `GPL-3.0-or-later`, not `MIT OR Apache-2.0` like the
rest of the `groblens` crate and the rest of this repository.**

## Why

`lilyforge-2.24.ly` and `lilyforge-2.26.ly` run **inside LilyPond's own Guile interpreter**,
written directly against LilyPond's internal Scheme API (`ly:grob-property`, `ly:make-engraver`,
`after-line-breaking` callbacks, and the rest). They are loaded into a real `lilypond` process via
`-dinclude-settings`, not compiled or linked by anything in this repository. None of the reasoning
that lets the rest of this codebase carry a permissive licence — that it merely invokes `lilypond`
as a separate process — applies to code that runs *inside* that process against its own internal
interfaces. See `docs/LICENSING.md` §1.2 for the full analysis and [ADR-0010](../../../docs/adr/0010-licensing-split.md).

## What this means in practice

- Every `.ly` file in this directory carries its own `% SPDX-License-Identifier:
  GPL-3.0-or-later` header. (`%` is LilyPond's own comment syntax, since `-dinclude-settings`
  requires "LilyPond syntax" — not Scheme's `;;`, which `docs/LICENSING.md`'s own example
  illustrates for a `.scm` file; see `docs/GROBLENS-PROBE.md` for this deviation, recorded rather
  than silently applied.)
- `crates/groblens/src/**` (everything outside this directory) remains `MIT OR Apache-2.0`.
- A distribution containing these files conveys `GPL-3.0-or-later` material and must satisfy that
  licence's terms, including source availability — see `docs/LICENSING.md` §5.
- `cargo deny check` cannot see this directory at all: it is not a Cargo dependency and appears
  nowhere in `cargo metadata`. Do not take a green `deny` job as saying anything about the licence
  of the files here.

## Provenance

`PROVENANCE.md` in this directory records which real LilyPond installation generated each file,
and when. Regenerate a file with:

```bash
cargo xtask gen-probe --lilypond /path/to/lilypond
```

Never hand-edit `lilyforge-*.ly` — every fact in it (which grob types exist, and the empirically
measured exclusions and workarounds baked into it) comes from a real installation or from measured
behaviour recorded in `docs/GROBLENS-PROBE.md`, not from a hand-transcribed guess.
