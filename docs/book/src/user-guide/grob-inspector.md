# Grob Inspector

A **grob** — LilyPond's own word, short for *graphical object* — is one thing the engraver drew: a
note head, a stem, a slur, a bar number, a lyric syllable. The Grob Inspector lets you point at one
in the rendered score and find out what it is, what it belongs to, and where it came from.

## Rebuild with inspection first

An ordinary build produces a score. It does not produce a description of the objects inside it, so
the Inspector opens with **No instrumented build yet** and a **Rebuild with Inspection** button.

Pressing it recompiles the score with LilyForge's Scheme probe attached, which reports what the
engraver made as it makes it. The build takes several times as long as an ordinary one; until it
finishes the panel shows [its step and the time elapsed](building.md#while-a-build-runs), with a
button to cancel it, and the rebuild button waits. **The instrumented build produces byte-identical output to the plain
one** — that invariant is checked against the whole fixture corpus on every change to the probe, and
a probe that perturbed the layout would be worthless, because you would be inspecting a different
score from the one you are looking at. The same button appears in every panel that needs
instrumented data, and it always means the same thing.

## Selecting a grob

Right-click in the preview. The point is sent to the backend's spatial index, which returns
*every* grob there, ranked — a note head, the stem attached to it, the beam over both — rather
than guessing which one you meant. The candidates appear in the menu under the pointer; choosing
one opens the Inspector (if it was closed) and shows that grob's detail. A left click keeps doing
what it always did: [jumping to the source](building.md#point-and-click-both-ways).

If the score you are looking at came from an ordinary build, the menu says there is no grob data
for it and offers to open this panel, where **Rebuild with Inspection** is.

You can reach a grob from the Inspector's own query list too — filter by type or interface and
pick from the results — which is the better route when you know *what* you are looking for rather
than *where* it is.

You can also arrive from the other direction: the **Collisions** and **Spacing** panels offer
*Inspect* actions on each participant of a finding, which select that grob here.

## The detail view

For the selected grob:

- **Type** and **Interfaces** — what it is, and which behaviours it implements.
- **Caused by** — the engraver that made it, best-effort: LilyPond does not always expose a
  grob's cause, and where it does not, the field says so rather than inventing a plausible engraver.
- **System** and **Page** — where it sits in the finished layout.
- **Extent (X)** and **Extent (Y)** — its measured size, when the engine had already resolved it at
  the moment the probe ran. For some grob types it genuinely has not been computed yet (a stem's
  vertical extent, a lyric hyphen's), and those read as unresolved instead of as zero.
- **X-parent** and **Y-parent** — two separate fields, deliberately.
- **Pieces** — for a spanner broken across systems, the pieces it was broken into.

**Jump to source** takes you to the LilyPond that produced the object, through `\include`s, using
the same mechanism as [point-and-click](building.md#point-and-click-both-ways).

### Why there are two parents

A grob's horizontal reference point and its vertical reference point are frequently different
objects: a note head may be positioned horizontally relative to its paper column and vertically
relative to its staff. LilyForge shows **X-parent** and **Y-parent** as two independent, separately
navigable fields, and never collapses them into a single "parent" — the collapse would be a
convenient lie, and would misexplain the majority of "why is this thing *there*" questions.

## Filtering and comparing

The result list can be filtered by **type**, by **interface** and by **page** — the filtering is
done by the query engine, not by hiding rows in the interface, so a filtered result is a real query
result. **Compare** shows two or more grobs' detail views side by side, which is the fastest way to
see why two objects that look alike behave differently.

## The Geometry Overlay

The overlay draws the geometry the backend measured, directly over the rendered page, in the
preview's own coordinate space. Four layers toggle independently, with a legend:

- **Extents** — the bounding boxes the engine assigned.
- **References** — reference points.
- **Skylines** — the outlines used for vertical spacing decisions.
- **Parentage** — lines from a grob to its X- and Y-parents.

Only the primitives for the visible part of the page are requested, so the overlay stays usable on
a dense page. It follows zoom and pan exactly, because it shares the preview's transform rather
than computing its own.

## What to do next

Once you can see *what* an object is, the next question is *why it looks like that*:
[Property Provenance](property-provenance.md) answers it for any single property, and the
[Override Generator](override-generator.md) turns the answer into an edit.
