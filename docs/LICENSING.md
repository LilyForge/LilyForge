# Licensing analysis

> **Purpose**: record why LilyForge's components are licensed as they are, so the reasoning can be
> reviewed rather than assumed.
> **Audience**: contributors, downstream users, distributors, and anyone qualified to tell us we
> are wrong.

> ## This is an engineering analysis, not legal advice
>
> It is written by software engineers, records the reasoning applied to a technical question, and
> has not been reviewed by a lawyer. It is published so that it *can* be reviewed. If you are
> making a decision that depends on it, obtain your own advice.
>
> This analysis is **re-verified when the project is packaged**, before any public release.

## 1. The facts

**LilyPond is licensed `GPL-3.0-or-later`.** This is not in dispute and nothing here seeks to
work around it.

**LilyForge contains two kinds of code with materially different relationships to LilyPond.**
That distinction is the whole of this document.

### 1.1 The Rust crates

The crates under `crates/` and the applications under `apps/` invoke `lilypond` as a **separate
process**, through the operating system's process-creation facilities. Specifically, they:

- **do not link** against LilyPond, statically or dynamically;
- **include no LilyPond source code**;
- **do not embed `libguile`**;
- **do not vendor, patch or redistribute** LilyPond;
- communicate only by command-line arguments, environment variables, files and standard streams.

This is a design decision recorded in [ADR-0009](adr/0009-out-of-process-lilypond.md), taken for
security, multi-version support and licensing reasons together — not a licensing manoeuvre applied
after the fact. It is also enforced structurally: an in-process optimisation would require an ADR
that explicitly addresses its licensing consequence.

Nothing in the crates is derived from LilyPond. Where they encode knowledge *about* LilyPond — the
grammar, grob names, property names — that knowledge is either extracted at runtime from the user's
own installation (`lilyparse`'s builtin database) or written from the public documentation.

**On the conventional reading, invoking a GPL program as a separate process through the operating
system does not create a derivative work of that program.** This is the same relationship a shell
script, a Makefile or a build system has to the compilers it calls. On that reading the crates may
carry a permissive licence, which is what maximises the project's stated goal: reuse by third-party
software ([VISION.md](VISION.md) §2).

**Licence**: `MIT OR Apache-2.0` for the crates. The applications that combine them are
`GPL-3.0-or-later` by choice rather than obligation; see [ADR-0015](adr/0015-gpl-applications.md).

### 1.2 The Scheme probe

The files under `crates/groblens/probe/` are different in kind, and no part of the reasoning above
applies to them. They are:

- **loaded and executed inside LilyPond's own Guile interpreter**;
- **written against LilyPond's internal Scheme API** — `ly:grob-property`,
  `ly:make-unpure-pure-container`, grob callbacks, `after-line-breaking` hooks;
- **meaningless outside a LilyPond process**. They do nothing on their own and cannot be reused
  anywhere else.

Whatever conclusion one reaches about process separation for the Rust crates, none of it covers
code that runs inside the other program's interpreter against its internal interfaces.

We therefore take the conservative position. The probe is licensed `GPL-3.0-or-later` — the same
licence as the program it runs inside, and the choice aligned with the community whose work makes
LilyForge possible.

The cost of this choice is close to zero: nobody would reuse the probe away from LilyPond, because
there is nothing to reuse it for.

**Licence**: `GPL-3.0-or-later`.

### 1.3 The playback performer

`crates/lilyplay/performer/lilyforge-performance.ly` (ADR-0012) is the second file of the probe's
kind: a Scheme performer loaded into LilyPond through `-dinclude-settings` that records the notes
LilyPond performs, written against `make-performer`, `ly:context-current-moment` and
`ly:input-file-line-char-column`. The same analysis applies, with the same result.

`lilyplay::performance::PERFORMER_SOURCE` embeds its text with `include_str!`, so a binary that
links `lilyplay` carries that text as data in order to write it beside a build. The Rust code that
does so remains permissive; the embedded file keeps its own licence, and a distribution conveys it
exactly as it conveys the probe (§5).

**Licence**: `GPL-3.0-or-later`.

### 1.4 Playback and sound assets

The playback backends link `cpal` (Apache-2.0), `midir` (MIT) and `rustysynth` (MIT); on Linux the
first two reach the system's `libasound` dynamically. LilyForge ships **no** sound bank: the
proofreading voice computes every waveform, and a SoundFont is read at run time from a path the user
chose and is never copied, cached or redistributed ([MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §9).

## 2. Summary table

| Path | Licence | Relationship to LilyPond |
|---|---|---|
| `crates/*/src/**` | `MIT OR Apache-2.0` | Invokes `lilypond` as a separate process |
| `apps/**` | **`GPL-3.0-or-later`** | Same; the licence is a project choice (ADR-0015) |
| `xtask/**` | `MIT OR Apache-2.0` | Build tooling only |
| `docs/**` | `MIT OR Apache-2.0` | Documentation |
| `crates/groblens/probe/**` | **`GPL-3.0-or-later`** | **Runs inside LilyPond's Guile** |
| `crates/lilyplay/performer/**` | **`GPL-3.0-or-later`** | **Runs inside LilyPond's Guile** |
| `fixtures/**`, `examples/**` | See §4 | Test and example material |

Note carefully that `crates/groblens/` and `crates/lilyplay/` have **mixed licensing internally**:
their Rust source is permissive, and their `probe/` and `performer/` subdirectories are not.

## 3. Files and headers

At the repository root:

- **`LICENSE-MIT`** — the MIT licence text.
- **`LICENSE-APACHE`** — the Apache License 2.0 text.
- **`LICENSE`** — explains the dual licence and points at the probe exception.

Per-file SPDX identifiers are the convention ([CONVENTIONS.md](CONVENTIONS.md) §9):

```text
// SPDX-License-Identifier: MIT OR Apache-2.0
```

for Rust and TypeScript, and

```text
% SPDX-License-Identifier: GPL-3.0-or-later
```

for the LilyPond files under `crates/groblens/probe/` and `crates/lilyplay/performer/`, which run
inside LilyPond's own Guile interpreter.

**Those files carry their own SPDX headers**, and each directory has a `README` stating the licence
difference in plain terms — because a contributor editing `crates/groblens/` will otherwise
reasonably assume one licence applies throughout.

The dual `MIT OR Apache-2.0` form is the Rust ecosystem convention: MIT for simplicity and broad
compatibility, Apache-2.0 for its explicit patent grant. The user chooses either.

## 4. Third-party material

Material that is not our own carries its own terms and is attributed separately:

- **Font files.** LilyPond's Emmentaler and related fonts have their own licensing. LilyForge does
  not bundle LilyPond ([NON-GOALS.md](NON-GOALS.md) §6), so fonts are read from the user's
  installation at runtime and not redistributed. Should any font ever be bundled, its terms are
  recorded here first.
- **Example scores.** Every score under `examples/` or `fixtures/` states its provenance and terms.
  Scores of unknown provenance are not committed. Public-domain music engraved by us is ours;
  material taken from elsewhere is attributed and its licence recorded.
- **Material derived from LilyPond documentation.** Quotations in [GLOSSARY.md](GLOSSARY.md) and
  the ADRs are short, attributed excerpts cited for identification and technical accuracy.
  LilyPond's documentation is under the GNU FDL; substantial reproduction would carry its terms, so
  we cite and link rather than copy.
- **Rust and JavaScript dependencies.** Audited by `cargo deny` in CI, with an allowed-licence list
  in `deny.toml` reviewed before the first public release.

## 5. Consequences for distributors

Anyone redistributing LilyForge should note:

1. A distribution containing `crates/groblens/probe/**` or `crates/lilyplay/performer/**` — which
   includes any binary linking `lilyplay`, since it embeds the performer's text — conveys
   `GPL-3.0-or-later` material and must satisfy that licence's terms for those files, including
   source availability.
2. A distribution of the Rust crates alone — for example a crates.io release of `lilyparse` — is
   permissively licensed throughout.
3. LilyPond itself is **not** distributed by us. Users install it separately, and its licence is
   between them and the LilyPond project.
4. Automated licence scanners frequently mis-handle mixed licensing within one directory tree.
   Expect to have to configure yours.
5. **`articulate.ly` is `GPL-3.0-only` and is never redistributed by us.** A build in LilyForge's
   interpreted playback mode ([ADR-0013](adr/0013-expressive-midi.md),
   [MIDI-PLAYBACK.md](MIDI-PLAYBACK.md) §12) makes LilyPond `\include` `ly/articulate.ly` **by name,
   from the user's own installation**, resolved with `ly:find-file`. The file is not vendored, not
   copied into this repository, and not shipped in any artifact we produce; a test asserts that its
   text has not entered the tree.

   The combination loaded into Guile at run time — LilyPond, `articulate.ly`, and LilyForge's own
   `GPL-3.0-or-later` interpretation — is therefore **GPLv3** while that process runs. That is a
   property of a process the *user* assembles on their own machine out of software they already
   have, in the same way running any GPL program is, and the analysis in §§1–4 is unaffected: **no
   LilyForge binary is touched by it**, because nothing here is linked and nothing here is
   distributed with it. The one obligation that follows is the one item 1 already states, for
   `crates/lilyplay/performer/**`, which now holds two files rather than one.

## 6. What would change this analysis

Stated explicitly, so the position stays honest:

- **Linking LilyPond or embedding `libguile`.** This would change the relationship fundamentally
  and would require the permissive position to be re-argued from scratch. It is forbidden by
  [ADR-0009](adr/0009-out-of-process-lilypond.md) partly for this reason.
- **Bundling LilyPond binaries** ([NON-GOALS.md](NON-GOALS.md) §6), which would make us a
  distributor of GPL software with all that entails.
- **Copying LilyPond source or documentation** into our tree beyond short attributed citations.
- **Qualified legal advice telling us this reasoning is wrong**, in which case the correct response
  is to correct the licensing, not the analysis.

## 7. Mechanical enforcement

[`deny.toml`](../deny.toml) at the repository root is the mechanical form of the analysis above.
Its `licenses` section carries an allow-list of permissive licences compatible with distributing
the crates as `MIT OR Apache-2.0`, a high confidence threshold, and an `exceptions` list that is
empty — every future exception is a per-crate entry with a comment explaining it, which makes
admitting one a reviewable event rather than a quiet edit. `cargo deny check` runs as a CI gate on
every push, across the five targets we build for, because a dependency can pull a differently
licensed crate in on one platform only.

Copyleft licences are denied. `MPL-2.0` is deliberately **not** on the allow-list: it is
file-level copyleft and would be tolerable in principle, but nothing in the graph needs it, and
admitting a licence in advance is how an allow-list stops meaning anything.

### What `cargo-deny` cannot see

**The probe is invisible to it.** `crates/groblens/probe/*.ly` is LilyPond and Scheme source that
LilyPond's own Guile interpreter loads at build time. It is not a Cargo dependency, it appears
nowhere in `cargo metadata`, and no licence scanner driven by the dependency graph will ever notice
that a `GPL-3.0-or-later` component sits inside a directory whose Rust source is permissive.

Two consequences, both stated here because they will otherwise be discovered too late:

1. **The generator is responsible for the probe's licence headers** — `cargo xtask gen-probe` writes
   `% SPDX-License-Identifier: GPL-3.0-or-later` on each file — and the `README` in that directory
   required by §3 must stay. No gate checks either.
2. **Packaging must re-verify this by inspection, not by running `cargo deny`.** A green
   `deny` job says nothing whatever about the probe.

This is the concrete form of the warning in §5(4): automated licence scanners mis-handle mixed
licensing within one directory tree, and ours is no exception.

## References

- [ADR-0010](adr/0010-licensing-split.md) — the decision this document supports.
- [ADR-0009](adr/0009-out-of-process-lilypond.md) — the technical fact the analysis rests on.
- [ADR-0006](adr/0006-scheme-probe.md) — what the probe is and why it must run inside LilyPond.
- [CONVENTIONS.md](CONVENTIONS.md) §9 — SPDX header rules.
- LilyPond project licensing: <https://lilypond.org/>
- The probe's creation, and the re-verification before release.
