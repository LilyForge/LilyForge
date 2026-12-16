# ADR-0010 — Split licensing: permissive Rust, GPL Scheme probe

**Status**: Accepted

## Context

LilyPond is licensed **GPL-3.0-or-later**. LilyForge's stated purpose is to be *infrastructure*
([VISION.md](../VISION.md) §2) — libraries that third parties, including proprietary tools, can
build on. Those two facts have to be reconciled deliberately rather than by default.

The reconciliation turns on a distinction that is real and technical, not a legal manoeuvre.
LilyForge contains two kinds of code with materially different relationships to LilyPond.

**The Rust crates** invoke `lilypond` as a **separate process** through the operating system
([ADR-0009](0009-out-of-process-lilypond.md)). They do not link against LilyPond, include no
LilyPond source, and embed no `libguile`.

**The Scheme probe** under `crates/groblens/probe/` is different in kind. It is **loaded and
executed inside LilyPond's own Guile interpreter**, is written against LilyPond's internal Scheme
API, and is meaningless outside a LilyPond process. Whatever one concludes about process separation
for the Rust crates, none of that reasoning applies here.

Treating both the same way would be wrong in one direction or the other: a uniformly permissive
licence would ignore the probe's actual relationship to LilyPond, and a uniformly copyleft licence
would defeat the reuse goal for code that merely spawns a subprocess.

## Decision

**Licence by relationship, not by repository.**

| Component | Licence |
|---|---|
| All Rust crates under `crates/` | `MIT OR Apache-2.0` |
| All applications under `apps/` | `MIT OR Apache-2.0` |
| `xtask/`, tooling, documentation | `MIT OR Apache-2.0` |
| Scheme files under `crates/groblens/probe/` | **`GPL-3.0-or-later`** |

Mechanics:

- `LICENSE-MIT` and `LICENSE-APACHE` at the repository root, with `LICENSE` explaining the dual
  licence and pointing at the probe exception.
- SPDX identifiers on every source file:
  `// SPDX-License-Identifier: MIT OR Apache-2.0` for Rust and TypeScript,
  `;; SPDX-License-Identifier: GPL-3.0-or-later` for the probe's Scheme files, applied when they
  are created in the probe.
- The reasoning is recorded in [LICENSING.md](../LICENSING.md) and **re-verified when the project
  is packaged**
  before any public release.
- Fonts, example scores and material derived from LilyPond documentation carry their own terms and
  are attributed separately.

The dual `MIT OR Apache-2.0` form is the Rust ecosystem convention: MIT for simplicity and
compatibility, Apache-2.0 for its explicit patent grant, with the choice left to the user.

**This ADR records an engineering analysis, not legal advice.** Its purpose is to make the
reasoning explicit so it can be reviewed and, if necessary, corrected by someone qualified.

## Alternatives considered

**GPL-3.0-or-later for everything.** The conservative choice, removing all doubt and aligning with
the community LilyForge serves. Rejected because it defeats the project's central purpose:
`lilyparse` and `lilycore` contain no LilyPond code and have obvious uses far from LilyPond, and
copyleft would exclude exactly the third-party adoption that [VISION.md](../VISION.md) §6 names as
a success criterion. It would also make LilyForge unusable inside proprietary publishing pipelines,
where a number of professional engravers work.

**`MIT OR Apache-2.0` for everything, including the probe.** Simplest to administer. Rejected
because the probe genuinely is different: it executes inside LilyPond's interpreter against
LilyPond's internal API, so applying process-separation reasoning to it would be applying an
argument outside its premises. The conservative choice costs us very little — the probe is not code
anyone would reuse away from LilyPond.

**LGPL for the crates.** A middle position permitting linking from non-free software. Rejected as
a poor fit for Rust, where static linking is the norm and the LGPL's relinking provisions map badly
onto the ecosystem's practice; it would create obligations most Rust consumers cannot easily
satisfy.

**MIT only, without Apache-2.0.** Rejected for the absence of an explicit patent grant, which
several corporate adopters require, and for divergence from the Rust ecosystem default.

## Consequences

**Positive.**

- The Rust crates are genuinely reusable, including in commercial and proprietary contexts, which
  is what makes the infrastructure thesis testable.
- The conservative choice is taken exactly where the relationship to LilyPond is closest, which is
  the community-aligned position and the one least likely to require revisiting.
- Dual MIT/Apache-2.0 matches the ecosystem, so consumers meet no unfamiliar terms.
- Recording the analysis makes it reviewable rather than implicit.

**Negative.**

- **Contributors must know which licence applies to the file they are editing.** A contribution to
  the probe is under different terms from one to `groblens`'s Rust code, in the same crate
  directory. A genuine trap, stated in [CONTRIBUTING.md](../../CONTRIBUTING.md) and in the probe
  directory itself.
- **Distribution is more complex.** Any package containing the probe must convey
  `GPL-3.0-or-later` terms alongside the permissive ones, and `cargo deny` and release tooling must
  handle the split rather than assume one licence per repository.
- **The analysis could be wrong.** The reasoning about out-of-process invocation is the
  conventional reading, not a judicial finding. If it is mistaken, the correction affects every
  crate and every downstream consumer. Packaging re-verifies before release, but re-verification
  is not certainty.
- **Ongoing vigilance is required.** The permissive position depends on the Rust crates never
  linking LilyPond code, never vendoring its source, and never embedding `libguile` — a standing
  constraint on future design.
- **`crates/groblens/` has mixed licensing internally**, which some automated licence scanners
  handle poorly and which will generate questions from downstream users.

## References

- [LICENSING.md](../LICENSING.md) — the full analysis.
- [ADR-0009](0009-out-of-process-lilypond.md) — the fact the permissive position rests on.
- [ADR-0006](0006-scheme-probe.md) — what the probe is and why it must be Scheme.
- [VISION.md](../VISION.md) §2, §6 — the reuse goal this serves.
- The probe (probe and SPDX headers), and the re-verification before release.
