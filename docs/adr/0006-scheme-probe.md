# ADR-0006 — Scheme instrumentation probe for grob introspection

**Status**: Accepted

## Context

The Grob Inspector, the geometry overlays, property provenance, the collision debugger and the
Override Generator all need the same thing: **the internal state of the grobs LilyPond created,
correlated with the elements it printed**. Without it none of LilyForge's distinctive features
exist and the project reduces to another editor.

LilyPond exposes none of this externally; its grobs live and die inside the process. But it does
run Guile Scheme, it does let users define callbacks on grob properties, and it does provide
[`output-attributes`](../GLOSSARY.md#output-attributes) — a documented grob property whose alist is
written into the output.

That last fact is the whole opportunity, and it is verified rather than assumed:

> An alist of attributes for the grob, to be included in output files. When the SVG typesetting
> backend is used, the attributes are assigned to a group (`<g>`) containing all of the stencils
> that comprise a given grob.
>
> — `scm/lily/define-grob-properties.scm:883`, LilyPond 2.26.0

## Decision

Obtain grob introspection by **injecting a Scheme instrumentation layer — the
[probe](../GLOSSARY.md#probe-lilyforge-term) — into LilyPond builds**, living in
`crates/groblens/probe/*.scm` and loaded via LilyPond's own include mechanism.

The probe:

1. assigns a [grob id](../GLOSSARY.md#grob-id-lilyforge-term) to each grob;
2. writes that id into `output-attributes`, so the SVG carries it;
3. collects geometry and property values at
   [`after-line-breaking`](../GLOSSARY.md#after-line-breaking), the point at which layout is final;
4. emits a versioned [grob manifest](../GLOSSARY.md#grob-manifest-lilyforge-term) to a file, read
   by a streaming Rust parser.

The probe is a **first-class component**: versioned, tested against every supported LilyPond
version, and licensed `GPL-3.0-or-later` ([ADR-0010](0010-licensing-split.md)).

### The non-negotiable invariant

> **An instrumented build must produce a layout byte-identical to an uninstrumented build of the
> same source with the same LilyPond version and arguments.**

Not "visually indistinguishable". Not "within tolerance". **Byte-identical**, verified by binary
comparison of the output across the entire fixture corpus, as a gate in CI.

The reason is not fastidiousness. If instrumentation perturbs layout, everything LilyForge reports
describes a score the user is not looking at. A tool that silently explains the wrong score is
worse than no tool.

The invariant constrains the implementation absolutely. The probe **observes and must not
participate**: it may not modify a property that layout reads, may not force evaluation of a
[pure callback](../GLOSSARY.md#unpurepure-containers) out of order, and may not insert grobs.
`output-attributes` is safe because it is consumed at output time and has no effect at all on the
PostScript backend — which is itself evidence that it is not an input to layout.

### Fallback strategy, if the invariant cannot be met

Determined in the probe by measurement, in order of preference:

1. **Narrow the instrumentation.** If a collection point perturbs layout, drop it and accept
   reduced data. A smaller honest dataset is acceptable; a complete corrupted one is not.
2. **Two-pass builds.** Produce the user's artifacts from a clean build and the manifest from a
   separate instrumented build, presenting inspection data only when the two layouts match. Costs a
   second compilation; preserves correctness.
3. **Reduce scope to SVG-derived data only.** Geometry from the SVG plus point-and-click
   correlation, with no property snapshots. This loses provenance — the headline feature — and
   would be reported as such, not quietly shipped.

What we will **not** do is ship instrumentation that perturbs layout and call the difference
negligible.

## Alternatives considered

**Parse the PDF.** Glyphs and positions only — no grob identity, no property values, no interface
information. It could not answer "what is this object?", let alone "why is this property this
value?". Rejected as insufficient for the actual goal.

**Parse the SVG alone, without correlation.** Better than PDF, since the SVG has structure and
point-and-click gives a source link. Still yields no property values, no interfaces and no
skylines, so provenance and real collision analysis remain impossible. Retained as fallback 3, not
as the plan.

**Patch LilyPond to emit introspection data.** Complete access, but rejected: it violates non-goal
1 in [NON-GOALS.md](../NON-GOALS.md), requires users to install our LilyPond, and creates a
permanent maintenance burden against upstream.

**Reimplement layout to infer geometry.** Rejected as absurd in cost and wrong in principle: we
would be explaining our own engine, not LilyPond's ([NON-GOALS.md](../NON-GOALS.md) §2).

## Consequences

**Positive.** This is the enabling mechanism of the ecosystem: it uses a documented, supported
LilyPond property rather than an internal one, works with the user's own installation, and yields
data available nowhere else.

**Negative.**

- **This is the largest technical risk in the project.** The probe is where the ecosystem is
  shown to be buildable as designed, or not.
- **The invariant may not hold**, and we will not know until it is measured on the full corpus.
- **Performance overhead** — per-grob collection on a 200-page score costs time and memory, and
  must be measured against a declared budget rather than assumed acceptable.
- **Version coupling.** The probe uses LilyPond's internal Scheme API, which carries no stability
  guarantee. Every release may break it — a permanent maintenance obligation.
- **Licence split.** The probe must be `GPL-3.0-or-later` while the rest is permissive,
  complicating distribution and contributor guidance ([LICENSING.md](../LICENSING.md)).
- **Failure must be survivable**: if the probe cannot load, the build still produces normal output
  and inspection reports itself unavailable — more paths to implement and test.

## References

- `scm/lily/define-grob-properties.scm:883` (2.26.0) — `output-attributes`.
- [GLOSSARY.md](../GLOSSARY.md#output-attributes); [ARCHITECTURE.md](../ARCHITECTURE.md) §6.3, §7.
- [ADR-0007](0007-svg-primary-backend.md), [ADR-0009](0009-out-of-process-lilypond.md),
  [ADR-0010](0010-licensing-split.md). The probe.
