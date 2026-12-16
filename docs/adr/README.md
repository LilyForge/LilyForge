# Architectural Decision Records

> **Purpose**: index the decisions that shape LilyForge, and state the rules governing them.
> **Audience**: anyone proposing, reviewing or questioning an architectural choice.

An ADR records **one decision**, the context that forced it, the alternatives that were genuinely
plausible, and the consequences — including the costs. Its purpose is to stop settled questions
from being relitigated, and to let a future reader disagree with a decision on the basis of the
reasoning that produced it rather than by guessing at it.

## Index

| ADR | Decision | Status |
|---|---|---|
| [0001](0001-lossless-cst.md) | Lossless CST rather than an AST | Accepted |
| [0002](0002-native-rust-parser.md) | Parse LilyPond in native Rust, not via Guile | Accepted |
| [0003](0003-incremental-query-engine.md) | Analysis as a memoised query database | Accepted |
| [0004](0004-logic-in-rust.md) | All domain logic in Rust; the GUI decides nothing | Accepted |
| [0005](0005-tauri-react-monaco.md) | Desktop IDE on Tauri v2, React, Monaco | Accepted |
| [0006](0006-scheme-probe.md) | Grob introspection via an injected Scheme probe | Accepted |
| [0007](0007-svg-primary-backend.md) | SVG as the inspection backend | Accepted |
| [0008](0008-lilybridge-boundary.md) | One protocol crate at the Rust/TS boundary | Accepted |
| [0009](0009-out-of-process-lilypond.md) | LilyPond is always an external process | Accepted |
| [0010](0010-licensing-split.md) | Permissive Rust crates, GPL Scheme probe | Accepted |
| [0011](0011-local-recovery-and-embedded-desktop-e2e.md) | Rust-owned recovery and feature-gated embedded desktop E2E | Accepted |
| [0012](0012-midi-proofreading-playback.md) | MIDI proofreading through a Rust timeline, an in-process synthesizer and evidence-only following | Accepted |
| [0013](0013-expressive-midi.md) | Expressive MIDI produced by LilyPond, as a second score that only sounds | Accepted |
| [0014](0014-native-termination-barrier.md) | AppKit termination uses the existing recovery and window-close barrier | Accepted |
| [0015](0015-gpl-applications.md) | The applications are `GPL-3.0-or-later` | |

## Format

Every ADR uses the same sections, in this order:

1. **Title** — `ADR-NNNN — <decision>`, phrased as the decision taken, not the question asked.
2. **Status** — `Proposed`, `Accepted`, `Rejected`, or `Superseded by ADR-NNNN`.
3. **Context** — the forces that made a decision necessary. Facts, not preferences. Claims about
   external systems cite their source.
4. **Decision** — what was decided, stated so that a reader can tell whether an implementation
   complies with it.
5. **Alternatives considered** — options that were genuinely plausible, each with the reason it
   was not chosen. A straw man is not an alternative.
6. **Consequences** — what follows, **positive and negative**. An ADR that lists no costs has not
   finished thinking. Every ADR here states at least two concrete negative consequences.
7. **References** — related ADRs, documents, verified sources, and the code that implements it.

Keep an ADR under **900 words**. Length is not evidence of thought.

## The immutability rule

**An ADR is immutable once its status is `Accepted`.**

It records what was decided and why *at the time it was decided*. Editing it to match later
understanding destroys the record and makes the archive untrustworthy — the point of an ADR is
that it can be read years later as evidence of the reasoning that was actually applied.

To change a decision:

1. Write a **new ADR with a new number** stating the new decision, and explaining in its *Context*
   what changed — new information, new requirements, a measurement that contradicted an assumption.
2. Set the old ADR's status to **`Superseded by ADR-NNNN`**. That single line is the only edit
   ever permitted to an accepted ADR.
3. Update this index.
4. Update any document that cited the superseded decision.

Permitted exceptions, which are corrections rather than revisions: fixing a broken link, a typo, or
a factual citation that was wrong when written. Anything that changes the meaning of the decision or
its reasoning requires a new ADR.

## When an ADR is required

Write one for a decision that is **expensive to reverse**, **constrains other components**, or is
**likely to be questioned later by someone who was not there**. In particular:

- Any deviation from [CONVENTIONS.md](../CONVENTIONS.md), including any use of `unsafe` or any
  crate not carrying `#![deny(missing_docs)]` and `#![forbid(unsafe_code)]`.
- Any breaking change to a published public API.
- Any change to the dependency rules in [ARCHITECTURE.md](../ARCHITECTURE.md) §2.1.
- Adopting a foundational dependency that would be costly to replace.

A decision that is cheap to reverse and local to one module does not need an ADR. A comment does.

## Relationship with RFCs

An **RFC** proposes and discusses a change; an **ADR** records the decision that resulted. A
substantial RFC typically produces an ADR when accepted, and the ADR cites the RFC. The RFC process
does not exist yet; it will live under `docs/rfc/`.

## Numbering

Sequential from `0001`, zero-padded to four digits, never reused — including for rejected and
superseded ADRs, which stay in place. Filenames are `NNNN-kebab-case-title.md`.
