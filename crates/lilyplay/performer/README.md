# `crates/lilyplay/performer/` — licensing

**The files in this directory are licensed `GPL-3.0-or-later`, not `MIT OR Apache-2.0` like the rest
of the `lilyplay` crate.**

## Why

`lilyforge-performance.ly` runs **inside LilyPond's own Guile interpreter**. It is loaded into a real
`lilypond` process through `-dinclude-settings` and written against LilyPond's internal Scheme API
(`make-performer`, `ly:context-current-moment`, `ly:event-property`, `ly:input-file-line-char-column`).
The reasoning that lets the rest of this repository carry a permissive licence — that it only runs
`lilypond` as a separate process — does not apply to code that runs inside that process. This is the
rule [ADR-0010](../../../docs/adr/0010-licensing-split.md) states for `groblens`'s probe, applied to
the second file of the same kind ([ADR-0012](../../../docs/adr/0012-midi-proofreading-playback.md) §6).

## What this means in practice

- The file carries its own `% SPDX-License-Identifier: GPL-3.0-or-later` header (`%`, LilyPond's
  comment syntax, as the probe's files do).
- `crates/lilyplay/src/**` remains `MIT OR Apache-2.0`. `lilyplay::performance::PERFORMER_SOURCE`
  embeds this file's text so a build can write it beside its output; a distribution containing that
  text conveys `GPL-3.0-or-later` material and must satisfy that licence, as for the probe
  (`docs/LICENSING.md` §5).
- `cargo deny check` cannot see this directory: it is not a Cargo dependency.

## What it must never do

Change what LilyPond writes. `crates/lilyplay/tests/performance.rs` compiles every fixture with and
without it and requires byte-identical MIDI files.

## `lilyforge-expressive.ly`, and the file it includes

A second file lives in this directory under the same rule and for the same reason:
`lilyforge-expressive.ly` runs inside LilyPond's own Guile interpreter, written against LilyPond's
internal Scheme API (`toplevel-score-handler`, `ly:make-score`, `ly:music-property`,
`tempoWholesPerMinute`), so it is `GPL-3.0-or-later` too
([ADR-0013](../../../docs/adr/0013-expressive-midi.md)).

It asks LilyPond to `\include` **`ly/articulate.ly` from the user's own installation**, by name,
resolved with `ly:find-file`. That file is **`GPL-3.0-only`** — its own header says "under GPLv3
only, not GPLv3+" — and this matters in two directions:

- **It is never vendored.** No copy of it exists in this repository, and no artifact LilyForge
  produces contains it. `crates/lilyplay/src/expressive.rs`'s tests assert that the embedded text
  resolves it by name and carries none of its contents.
- **The combination is GPLv3 at run time.** A `lilypond` process that has loaded `articulate.ly`
  together with this directory's `GPL-3.0-or-later` files is a GPLv3 combination for as long as it
  runs. It is a process the *user* assembles on their own machine, out of software they already
  installed. **No LilyForge binary is affected**: nothing here is linked into one, and nothing here
  is distributed alongside `articulate.ly`. `docs/LICENSING.md` §5 item 5 states this.

If `articulate.ly` is absent, the build says so once and keeps the two passes LilyForge writes
itself — the glissando and the fermata — which are this repository's own code and carry no such
condition.

### What it must never do

The same thing the performer must never do: change what LilyPond **draws**.
`crates/lilyplay/tests/expressive.rs` compiles every fixture of the shared corpus with and without
it, under a harness that gives every score a `\layout` and a `\midi` so the split is always
exercised, and requires byte-identical SVG page for page, on every installed supported release.
