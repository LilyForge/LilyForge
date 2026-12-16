# ADR-0007 — SVG as the primary backend for preview and inspection

**Status**: Accepted

## Context

LilyForge must display the engraved score and let the user select objects in it. Selection must
resolve to a specific [grob](../GLOSSARY.md#grob), because everything downstream — the Grob
Inspector, geometry overlays, property provenance, the Override Generator — begins with "which
object did the user click?".

LilyPond 2.26 offers three [output backends](../GLOSSARY.md#output-backend), verified from
`lilypond -dhelp`:

> backend ('ps) Select backend. Possible values are 'ps', 'cairo', and 'svg'.

The backends differ in one respect that decides this ADR. From
`scm/lily/define-grob-properties.scm:883-898`:

> When the SVG typesetting backend is used, the attributes are assigned to a group (`<g>`)
> containing all of the stencils that comprise a given grob. […] In the PostScript backend, where
> there is no way to group items, the setting of the `output-attributes` property has no effect.

**Only the SVG backend groups output per grob.** In PostScript the ink of a notehead and the ink of
its stem are undifferentiated marks on a page. Grob correlation is therefore not merely harder in
the other backends — it is unavailable, because the information is never emitted.

## Decision

Use the **SVG backend as the primary target for preview and inspection**.

PDF remains a first-class *output* format — it is what users print and send to publishers, and it
is produced by the normal `ps` or `cairo` path — but it is **not the inspection substrate**.
Inspection features operate on SVG artifacts.

The preview build profile therefore selects `-dbackend=svg`, and the
[probe](../GLOSSARY.md#probe-lilyforge-term) of [ADR-0006](0006-scheme-probe.md) writes grob ids
into [`output-attributes`](../GLOSSARY.md#output-attributes) knowing that the SVG backend will emit
them as `<g>` attributes. The two decisions are inseparable: ADR-0006 is only implementable because
of this one.

`groblens` parses the SVG, resolves nested transforms, indexes elements by page and system, and
correlates each `<g>` to a manifest record by its id. `textedit:` anchors are extracted from the
same document for point-and-click.

## Alternatives considered

**PDF with content-stream parsing.** Would let inspection run on the artifact users actually want,
avoiding a separate build. Rejected because the correlation is not there to recover: a PDF content
stream is drawing operators, and `output-attributes` has no effect on that path. We could recover
glyph positions but never grob identity, interfaces, or property values. Reconstructing which marks
belong to which object would be inference, and inference dressed as measurement is exactly what
[VISION.md](../VISION.md) §3.3 forbids. PDF also carries point-and-click links, but those give
source positions, not grobs — useful and insufficient.

**PNG with no correlation.** Simplest to render. Rejected outright: a raster image supports neither
object selection nor overlays that stay aligned under zoom, and discards all structure.

**The `cairo` backend.** Modern, produces both PDF and PNG, and is actively developed upstream.
Rejected for this purpose because it offers no per-grob grouping either, so it has the same
disqualifying property as `ps`. It remains a perfectly good choice for producing user-facing output
and is available as a build profile option.

**Use SVG for inspection but render the preview from PDF**, keeping the SVG hidden. Rejected as
strictly worse: it requires two builds anyway, and the overlays would then be drawn over a
rendering whose coordinates come from a *different* document — reintroducing exactly the alignment
uncertainty the SVG path avoids.

## Consequences

**Positive.**

- Element-level correlation with grobs becomes possible, which is the precondition for every
  distinctive LilyForge feature.
- SVG is a text format that Rust can parse with ordinary tooling; no PDF or PostScript
  interpreter enters the dependency graph.
- Vector rendering scales cleanly to any zoom level, and overlays drawn in the same coordinate
  space stay aligned exactly.
- The webview renders SVG natively, so the preview needs no rasteriser
  ([ADR-0005](0005-tauri-react-monaco.md)).
- `textedit:` anchors are present in the same document as the grob groups, so point-and-click and
  grob correlation come from one artifact.

**Negative.**

- **SVG rendering performance in the webview is now a first-order risk.** A 200-page orchestral
  score is an enormous quantity of vector geometry, and the three platform webviews
  ([ADR-0005](0005-tauri-react-monaco.md)) differ most exactly here. Page virtualisation with a
  memory budget is mandatory rather than an optimisation, and the preview owns it.
- **Two artifacts for one score.** Users want PDF; inspection needs SVG. Either builds run twice or
  the preview shows something structurally different from the deliverable. This costs build time
  and cache space, and the cache key must distinguish them.
- **The SVG and PDF paths can disagree.** They are different backends, and a rendering difference
  between preview and final output is a class of bug that would not exist with a single path. This
  must be checked as part of the fixture corpus rather than assumed away.
- **SVG output is verbose** — a large score produces very large files, which must be streamed and
  indexed rather than loaded whole, and never sent through the event bus as an inline payload
  ([ARCHITECTURE.md](../ARCHITECTURE.md) §5.2).
- **Font handling differs between backends**, so preview text metrics may not match the PDF exactly.
  Since geometry comes from the manifest rather than from measuring the SVG, this affects appearance
  rather than correctness — but users will notice and ask about it.

## References

- `lilypond -dhelp` (2.26.0) — backend values.
- `scm/lily/define-grob-properties.scm:883-898` — the `output-attributes` grouping behaviour and
  the PostScript limitation.
- `scm/lily/output-svg.scm:463-475` — `textedit:` anchor emission.
- [ADR-0006](0006-scheme-probe.md), [ADR-0005](0005-tauri-react-monaco.md).
- `lilybuild` (preview builds), SVG indexing and the preview UI.
