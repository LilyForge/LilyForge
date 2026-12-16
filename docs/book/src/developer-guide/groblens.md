# `groblens`: the Scheme probe, the manifest, the geometry engine, and the grob model

ADR-0006 named this the ecosystem's largest technical risk — everything LilyForge is *for* depends
on correlating a rendered mark with the internal grob that produced it, and LilyPond exposes none of
that externally.

The reference document is [`docs/GROBLENS-PROBE.md`][probe-doc] — the full empirical record behind
every non-obvious decision here, including three measured cases where the obvious design would
have perturbed layout. This page is the orientation.

[probe-doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/GROBLENS-PROBE.md

---

## The one seam: `output-attributes`

LilyPond documents exactly one property whose value survives into the SVG it emits:

```scheme
'((id . 123) (class . foo) (data-whatever . "bar"))
```

produces

```xml
<g id="123" class="foo" data-whatever="bar"> ... </g>
```

Everything in `groblens` exists to use this one seam honestly, under a non-negotiable constraint:
**an instrumented build must produce byte-identical non-SVG output to an uninstrumented one.**
`output-attributes` itself is safe — it has no effect at all on the PostScript backend — but
*reading* grob state to decide what to write into it is not automatically safe, which is where most
of this crate's care goes (below).

## The mechanism, worked example

`after-line-breaking` is a grob property documented as "a dummy property, used to trigger a
callback." Overriding it on a grob type, once, at `\Score`, fires the callback for every grob of
that type anywhere in the whole context tree, exactly once layout for that grob is final:

```scheme
#(define (lilyforge-probe grob)
   (ly:grob-set-property! grob 'output-attributes
     (list (cons 'data-grob-type "NoteHead") ...))
   (write (list 'grob ...) manifest-port)
   #f)

\layout {
  \context {
    \Score
    \override NoteHead.after-line-breaking = #lilyforge-probe
  }
}
```

`cargo xtask gen-probe` generates one such override per **real, discovered** grob type — never a
hand-transcribed list — and appends it to a version-independent Scheme core
(`xtask/src/command/gen_probe_core.scm`), producing the two files committed under
`crates/groblens/probe/`.

## Why the obvious reads were not safe, and what survived

The obvious design reads a grob's `X-extent`/`Y-extent`, its X/Y offset, and every property in
`all-user-grob-properties`. **Measured directly, all three perturb real PostScript output** — a
lyric-baseline shift, traced by bisecting a real byte-level diff back to one Scheme expression at a
time. All three are dropped; `docs/GROBLENS-PROBE.md` §4 has the full account, including why extents
specifically are frequent unpure/pure-container properties (reading one forces evaluation, and the
*timing* of that evaluation changes the result — exactly the hazard `docs/GLOSSARY.md`'s
`unpure/pure containers` entry warns about).

Two grob types — `BarNumber` and `MetronomeMark` — turned out to be sensitive to the mere presence
of an `after-line-breaking` override, independent of what the callback body does. `xtask`'s
`NEVER_INSTRUMENT` constant excludes both from every generated probe.

What survived: `GrobId` (context path, moment, ordinal, piece — all cheap, all measured stable),
`interfaces`, a best-effort `cause_context`, and a global `system` ordinal. `docs/ARCHITECTURE.md`
§6.3 has the resolved `GrobId` design in full.

## The Rust side

```rust
use groblens::inject::{instrumented_request, ProbeRegistry};
use groblens::manifest::ManifestReader;
use groblens::svg::SvgIndex;

let instrumented = instrumented_request(request, &ProbeRegistry::committed())?;
// ... run `instrumented` through `lilybuild::Builder`, setting the env var
// `groblens::inject::manifest_environment` names ...

let (header, reader) = ManifestReader::new(manifest_file)?;
for record in reader.records() {
    let record = record?; // truncation and per-record corruption are both `Result`, not panics
}

let index = SvgIndex::build(&svg_page_paths)?;
let element = index.grob(&some_grob_id);
```

`ManifestReader` is a streaming reader over one Guile `write`-emitted s-expression per line: a
build killed mid-write yields every complete record before the truncation, never a parse failure
for what did complete. `SvgIndex` composes nested SVG `transform=` attributes into one affine
matrix per element and correlates each `data-grob-*`-carrying `<g>` back to the `GrobId` the
manifest already assigned it — the whole point of writing the same identity into both channels.

## The coordinate-space chain, measured

`groblens::geometry` implements the chain `docs/GLOSSARY.md`'s `staff space` entry names: staff
spaces → points → SVG user units → screen pixels, applied in exactly one place. Two facts make this
chain non-obvious enough to be worth a page rather than a comment:

- **The SVG `viewBox` unit is staff-space itself, at 1:1** — measured directly against real
  LilyPond 2.26.0 output (an `A4` fixture's `viewBox` divided by its physical millimetres, on both
  axes), not assumed from any documentation. `StaffSize::staff_space_to_svg_units` is the identity
  function on the numeric value for exactly this reason.
- **1 staff space = 5 *TeX* points (1/72.27 inch) at the default global staff size — not the
  PostScript "big point" (1/72 inch).** `1.757299 mm / (25.4/72.27) = 4.999999`, against
  `1.757299 mm / (25.4/72.0) = 4.981319` for the PostScript point — close enough to pass a casual
  eyeball check and wrong under measurement. The ratio scales linearly with
  `#(set-global-staff-size N)`; `StaffSize` is always constructed from a specific build's own
  recorded value (`ManifestHeader::staff_space_points`), never the 5pt default, even though 5pt is
  what a reader sees in the common case.

```rust
use groblens::geometry::{to_screen_pixels, StaffSize, StaffSpace};

let staff_size = StaffSize::from_header_value(header.staff_space_points); // never assumed
let points = staff_size.staff_space_to_points(StaffSpace(1.2));
let pixels = to_screen_pixels(points, /* zoom */ 1.5, /* device_pixel_ratio */ 2.0);
```

`to_screen_pixels` is the *one* place the viewer's own zoom and device pixel ratio are applied —
both are explicit parameters, never state this crate holds, so the function has no notion of "the
current zoom," only "a given zoom."

## The dual X/Y parent chain, worked example

`docs/GLOSSARY.md`'s `reference point` entry: "a grob's X-parent and Y-parent are frequently
**different objects**... there is no single parent chain — there are two, and an inspector that
shows only one is lying." `groblens::model::GrobNode` enforces this with the type itself:

```rust
pub struct GrobNode {
    pub x_parent: Option<GrobId>, // never a single `parent` field
    pub y_parent: Option<GrobId>,
    // ...
}
```

A real build (`{ c'4 d'4 }`, instrumented via `lilyforge build --instrumented`) shows the ordinary
case, where both axes happen to agree — a `NoteHead`'s X-parent *and* Y-parent both resolve to its
`NoteColumn`:

```text
$ lilyforge grob inspect --manifest out/score.manifest \
    --id 'NoteHead|Voice/Staff/Score|0/1;0/1|0|-'
x-parent   NoteColumn|Voice/Staff/Score|0/1;0/1|0|-
y-parent   NoteColumn|Voice/Staff/Score|0/1;0/1|0|-
```

but the glossary's own caution is about the case where they *don't* agree — a
`self-alignment-interface` grob taking its horizontal position from a paper column and its
vertical position from a staff-related axis group. `GrobTree::absolute_position` composes each
axis's chain **independently**, so a caller asking "where is this grob" gets two answers computed
from two genuinely different ancestries, never one answer that silently picked a side.

**How the parent references are captured, and why not the obvious way**:
`crate::manifest::GrobRecord` does not carry a parent `GrobId` directly — a first design that
computed one in the Scheme probe, by reusing the same context-path/moment machinery a grob uses
for its own identity, measured over 35x slower on a large fixture (an uncached recursive walk
redone for every child sharing an ancestor). The probe instead assigns every grob a cheap, opaque,
per-build integer tag; `GrobTree::from_manifest` resolves a child's parent tag to a real `GrobId`
by building a `tag → GrobId` map from every record's own pair — exact, never ambiguous.
`docs/GROBLENS-PROBE.md` §9.2 has the full measurement, both designs, and the numbers.

## What is here now, and what is not

The crate also has spatial hit-testing (`groblens::query::SpatialIndex`, one `rstar` R-tree per
page), temporal query (`at_moment`/`in_measure`, using `groblens`'s own `ProbeMoment`), the
renderer-independent overlay model (`groblens::overlay` — declarative, styling-free primitives;
drawing anything is still not this crate's job), the bidirectional grob↔source map
(`groblens::sourcemap`), and property snapshots classified against `groblens`'s own generated
`DefaultGrobProperties` table (never `lilyparse::BuiltinDb` — see `model::properties`'s own module
documentation for why that dependency was avoided a third time). **Property provenance** (which
override actually won, and why), **collision analysis**, **spacing analysis** and **the Scheme
debugger** are `grobtrace`'s, built on everything this page describes, and
[`grobtrace`](grobtrace.md) is where they are documented.
