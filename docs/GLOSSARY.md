# Glossary

> **Purpose**: fix the exact vocabulary used by every LilyForge document and code comment.
> **Audience**: anyone writing or reviewing LilyForge code, including engineers with no prior
> LilyPond experience.

This glossary is **normative**. Terms defined here are spelled and used identically in
[ARCHITECTURE.md](ARCHITECTURE.md), the [ADRs](adr/README.md), rustdoc comments and identifiers.
Changing an entry is a `docs:` commit and obliges the author to update every code comment that
used the old term.

Two vocabularies are mixed here, and confusing them is the most common source of muddled design
discussion:

- **LilyPond domain** terms come from GNU LilyPond. They are verified against the local
  installation or the official manuals. We do not get to redefine them.
- **LilyForge terms** are ours. They are marked **LilyForge term** and never invented where a
  LilyPond term already exists.

## Verification method

Every LilyPond term below cites the file in the LilyPond data tree where its definition was read,
or the manual section that defines it. The data tree of the reference installation is:

```text
/opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0
```

Paths in the **Verified against** column are relative to that directory. LilyForge never hard-codes
this path: it is resolved at runtime by `lilytool`.

Reference version: **GNU LilyPond 2.26.0, Guile 3.0**. Where a definition is version-sensitive,
the entry says so. An entry that could not be verified carries the marker `TO VERIFY` together
with the specific question that must be answered; there is no confident prose about unchecked
behaviour anywhere in this file.

---

## LilyPond domain

### grob

A **graphical object**: the internal representation of one printable element of a score — a
notehead, a stem, a slur, a bar line, a lyric syllable.

Grobs are created by [engravers](#engraver) during the engraving pass, carry
[grob properties](#grob-property), belong to [contexts](#context), and are eventually asked to
produce a [stencil](#stencil). A grob is *not* the printed shape; it is the object that decides
what the printed shape will be.

Every grob type has a [grob description](#grob-description) giving its defaults. Grobs are the
primary observable of the whole LilyForge project: `groblens` exists to make them visible and
`grobtrace` exists to explain them.

**Verified against**: `scm/lily/define-grobs.scm` (4414 lines; the grob description alist).

**See also**: [item](#item), [spanner](#spanner), [grob interface](#grob-interface),
[stencil](#stencil), [grob id](#grob-id-lilyforge-term).

### stencil

An immutable, resolution-independent description of ink: an expression tree of drawing primitives
plus an X and Y [extent](#extent). A grob's `stencil` property holds either a stencil or the
callback that computes one.

A stencil knows its own dimensions, which is why layout can be computed before anything is
rasterised. Distinguish carefully: the grob is the decision-making object, the stencil is the
resulting drawing instruction, and the SVG element is the final serialised output.

**Verified against**: `scm/lily/define-grob-properties.scm:1321` —
`(stencil ,ly:stencil? "The symbol to print.")`; drawing primitives enumerated in
`scm/lily/define-stencil-commands.scm`.

### engraver

A plug-in attached to a [context](#context) that listens for music events and creates, configures
and finishes [grobs](#grob). Engravers are the units of composition of LilyPond's notation
behaviour: `\consists` adds one to a context, `\remove` takes one away.

Example: `Note_heads_engraver` in a `Voice` context turns note events into `NoteHead` grobs.
An engraver is the *cause* of a grob, and that causal link is what lets LilyForge answer "which
part of LilyPond produced this object?". Note that LilyPond's own `(ly:grob-property grob 'cause)`
— what `groblens::manifest::GrobRecord::cause_context` and the bridge's `cause-engraver` field
both carry — is *not* the engraver: it is the music event the grob came from, or another grob.
`docs/GROBLENS-PROBE.md` §5 has the details.

**Verified against**: `ly/engraver-init.ly` (1763 lines; every standard context lists its
`\consists` engravers).

**See also**: [translator](#translator), [iterator](#iterator).

### context

A named, nested environment in which music is interpreted and notation is produced. Contexts form
a tree; each holds [context properties](#context-property) and a set of [engravers](#engraver).

The standard hierarchy, from the reference installation:

| Context | Role | Defined at |
|---|---|---|
| `Score` | Top-level context. Cannot be nested in any other. | `ly/engraver-init.ly:729` |
| `StaffGroup` | Groups staves with a bracket and shared bar lines. | `ly/engraver-init.ly:468` |
| `Staff` | One staff. Owns clef, key, time signature, bar lines. | `ly/engraver-init.ly:61` |
| `Voice` | One polyphonic line. Owns notes, stems, beams. | `ly/engraver-init.ly:359` |
| `Lyrics` | Lyric syllables aligned to a voice. | `ly/engraver-init.ly:632` |
| `ChordNames` | Chord symbols. | `ly/engraver-init.ly:705` |
| `Dynamics` | A dedicated line for dynamics between staves. | `ly/engraver-init.ly:592` |
| `FiguredBass` | Figured bass figures. | `ly/engraver-init.ly:1110` |

`Score` is instantiated automatically when a `\score` or `\layout` block is processed and cannot
be created explicitly. The installation defines many further contexts (`DrumStaff`, `TabStaff`,
`ChoirStaff`, `MensuralVoice`, `VaticanaStaff`, `NullVoice`, `Devnull`, `OneStaff`, …); the
eight above are the ones the LilyForge documents assume by default.

**Commonly misunderstood**: the context tree is *not* the syntax tree. `\new Staff` in the source
creates a context at interpretation time, but contexts are also created implicitly by `\context`, by
aliases such as `Timing`, and by engravers themselves. `lilyparse` infers a **static approximation**
of this tree (`lilyparse::semantic`); the authoritative tree exists only inside a running LilyPond
process.

**Verified against**: `ly/engraver-init.ly`; `Score` description at `ly/engraver-init.ly:729-750`.

### context property

A named value held by a [context](#context) and inherited by the contexts below it, set with
`\set` and removed with `\unset`. Context properties configure *interpretation* — for example
`instrumentName`, `autoBeaming`, `measureLength`.

**Do not confuse with [grob property](#grob-property).** `\set` writes a context property;
`\override` writes a grob property through the context's `Grob.property` path. Getting this wrong is
the single most common LilyPond user error, and diagnosing it is a stated goal of `lilyls`.

**Verified against**: `scm/lily/define-context-properties.scm` (1094 lines).

### grob property

A named value attached to a [grob](#grob) — for example `stencil`, `X-offset`, `color`,
`thickness`. The value may be a literal or a callback computed on demand.

Grob properties are set from four places, and knowing which one won for a given property is
exactly what a [provenance chain](#provenance-chain-lilyforge-term) records: the
[grob description](#grob-description) default, an [`\override`](#override), a
[`\tweak`](#tweak), or a callback.

**Verified against**: `scm/lily/define-grob-properties.scm` (1861 lines).

### grob interface

A named bundle of [grob properties](#grob-property) plus a documented behavioural contract, which
a grob type declares that it supports. Interfaces are LilyPond's mechanism for shared behaviour
across grob types: `grob-interface` is universal, `item-interface` and `spanner-interface`
distinguish the two structural kinds, and interfaces such as `side-position-interface` or
`self-alignment-interface` mark participation in a positioning protocol.

Interfaces are the natural axis for filtering in the Grob Inspector: "show me every grob that
supports `side-position-interface`" is a more useful query than enumerating grob type names.

**Verified against**: `scm/lily/define-grob-interfaces.scm` (827 lines), via `ly:add-interface`;
`musical-paper-column-interface` at line 490, `non-musical-paper-column-interface` at line 499.

### grob description

The default property alist for a grob type, together with the list of
[interfaces](#grob-interface) it supports. It is the baseline against which every
[property snapshot](#property-snapshot-lilyforge-term) is compared to decide whether a value is a
default or a modification.

**Verified against**: `scm/lily/define-grobs.scm`; for example `NoteHead` at line 2595,
`Slur` at line 3166, `System` at line 3621.

### item

A [grob](#grob) that exists at a single horizontal position and can never be split across a line
break — a notehead, an accidental, a bar line.

**Verified against**: `scm/lily/define-grob-interfaces.scm` (`item-interface`).

### spanner

A [grob](#grob) that stretches between two points and **can be split across a line break** — a
slur, a beam, a hairpin, an octavation bracket.

**Commonly misunderstood**: after line breaking, one spanner in the source may exist as several
broken pieces in the output, each with its own geometry and its own SVG elements. Any LilyForge
model of grob identity must handle one source object mapping to *n* output objects; this is a
stated constraint on [grob id](#grob-id-lilyforge-term).

**Verified against**: `scm/lily/define-grob-interfaces.scm` (`spanner-interface`,
`unbreakable-spanner-interface` at line 819).

### paper column

A grob representing one discrete horizontal position in a [system](#system). Every
[item](#item) is attached, directly or through parents, to a paper column, and horizontal spacing
is computed between columns rather than between individual grobs.

A **musical** paper column groups musical items — noteheads, stems, dots, accidentals.

**Verified against**: `scm/lily/define-grobs.scm:2734` (`PaperColumn`);
`scm/lily/define-grob-interfaces.scm:490` (`musical-paper-column-interface`).

### non-musical column

A paper column that groups *breakable* items — clefs, bar lines, time signatures, key signatures,
breathing signs. Line breaks may only occur at non-musical columns, which is why they carry the
`line-break-permission`, `line-break-penalty`, `page-break-permission` and `page-break-penalty`
properties.

Explaining a [line breaking](#line-breaking) decision therefore means explaining the penalties and
permissions on non-musical columns — this is the data `grobtrace` reports.

**Verified against**: `scm/lily/define-grobs.scm:2515` (`NonMusicalPaperColumn`);
`scm/lily/define-grob-interfaces.scm:499` (`non-musical-paper-column-interface`, listing
`line-break-permission`, `line-break-penalty`, `page-break-permission`, `page-break-penalty`).

### system

One line of music as printed: all staves that are played simultaneously, from the left margin to
the right margin, after [line breaking](#line-breaking) has run. A page holds several systems.

Grob coordinates are most usefully expressed relative to the system that contains them, because
that is the frame in which they are laid out. `groblens` indexes by page and by system for
exactly this reason.

**Verified against**: `scm/lily/define-grobs.scm:3621` (`System`).

### skyline

A piecewise-constant outline describing the profile of a grob or a group of grobs along one axis:
the silhouette used for collision avoidance and for vertical spacing.

Skylines are held in pairs — one for each direction. `vertical-skylines` holds the skylines above
and below an object; `horizontal-skylines` holds those to its left and right.

Skylines, not bounding boxes, are what LilyPond actually uses to keep objects apart. A collision
analysis based on bounding boxes would report overlaps that LilyPond deliberately allows, so
`grobtrace` reasons on skylines.

**Verified against**: `scm/lily/define-grob-properties.scm:1406` —
`(vertical-skylines ,ly:skyline-pair? "Two skylines, one above and one below this grob.")`;
line 615 — `(horizontal-skylines ,ly:skyline-pair? "Two skylines, one to the left and one to the
right of this grob.")`. The `-ddebug-skylines` option renders them (`lilypond -dhelp`).

### extent

The size of an object along one axis, expressed as an interval `(left . right)` or
`(down . up)` in [staff space](#staff-space) units, **relative to the object's own
[reference point](#reference-point)**.

**Commonly misunderstood**: an extent is *not* an absolute position and *not* a bounding box in
page coordinates. `(-0.6 . 0.6)` means "0.6 staff spaces either side of my reference point". To
place anything on a page you must compose the extent with the offsets of the whole parent chain.
Getting this wrong produces overlays that are subtly misaligned at every zoom level, which is why
the coordinate-space conversions live in `groblens` and never in the frontend.

**Verified against**: `scm/lily/define-grob-properties.scm:1474` — "Extent (size) in the
X direction, measured in staff-space units, relative to object's reference point"; line 1495 for
`Y-extent`.

### reference point

The origin of a grob's own coordinate system. A grob's position is defined by its offset from its
parent's reference point: `X-offset` is measured relative to the **X-parent** and `Y-offset`
relative to the **Y-parent**.

**Commonly misunderstood, and important**: a grob's X-parent and Y-parent are frequently **different
objects**. A grob may take its horizontal position from a [paper column](#paper-column) and its
vertical position from a staff-related axis group. There is therefore no single "parent" of a grob
and no single parent chain — there are two, and an inspector that shows only one is lying.
`groblens` models X and Y parentage separately.

A further caution: `X-offset` and `Y-offset` are frequently ignored or modified by objects that
have their own positioning logic, even when the object supports `self-alignment-interface`.
An override of an offset that appears to do nothing is usually this, not a user error.

**Verified against**: `scm/lily/define-grob-properties.scm:1476` (`X-offset` — "moved relative to
its X-parent", including the note that many objects cause the setting to be ignored or modified),
line 1497 (`Y-offset`), line 1546 (`axis-group-parent-X`).

### staff space

The distance between two adjacent lines of a staff: LilyPond's fundamental unit of length.
Almost every measurement in a grob property is in staff spaces, which makes measurements
independent of the global staff size.

Converting staff spaces to points, then to SVG user units, then to screen pixels is a chain of
scale factors that must be applied in one place. That place is `groblens::geometry`, never the
GUI.

**Verified against**: used pervasively as the documented unit in
`scm/lily/define-grob-properties.scm` (for example lines 95, 314, 603, 684, 1474, 1495).

### moment

An exact rational point in musical time, used to say *when* something happens independently of
notation. Moments are compared and combined with exact rational arithmetic, never floating point.

LilyForge follows this rule: musical time is exact rationals throughout (`lilyparse::music`). A
moment also carries a grace-note component, so that grace notes can be ordered before the beat they
attach to without occupying time.

**Resolved empirically, against a real LilyPond 2.26.0.** The open question below asked two things:
whether comparison is lexicographic (main part first) and whether the grace component is always
non-positive.

- **Comparison is lexicographic, main part first.** Constructing `m3 = (main 1/4, grace -1/2)` and
  `m4 = (main 1/8, grace 0)` and comparing with `ly:moment<?`: `(ly:moment<? m3 m4)` is `#f` and
  `(ly:moment<? m4 m3)` is `#t`. A "real total time" model (`main + grace` as one rational) would
  put `m3` (`-1/4`) before `m4` (`1/8`) — the opposite answer — so the two models genuinely
  disagree here, and the real engine's answer is lexicographic-by-main. A same-main-part pair
  (`main 1/4`, grace `0` versus grace `-1/16`) confirms the grace part breaks ties the same way:
  the more negative grace sorts earlier.
- **Grace is negative in every real, in-context measurement, but this is a convention the engine's
  own code honours rather than an invariant every constructor enforces.** Probing `measurePosition`
  from inside a real `\grace { d16 }` block gives `grace=-1/16` immediately before the grace note
  and `grace=0` at the main note that follows. `ly:make-moment`'s two-rational convenience form
  (`(ly:make-moment main grace)`) actively **rejects** a positive `grace` argument, with a
  confusing, mis-attributed error blaming the *first* argument
  (`Wrong type argument in position 1 (expecting integer)`); its four-integer form
  (`(ly:make-moment main-num main-den grace-num grace-den)`) accepts a positive grace value without
  complaint. Two constructors disagreeing, and LilyPond's own `\afterGrace`
  (`ly/music-functions-init.ly`) achieving "grace notes after the beat" by shifting the surrounding
  timeline forward with an ordinary `\skip` rather than by constructing a moment with positive
  grace, is evidence for a convention rather than a hard invariant.
- **Accessors**: `ly:moment-main` and `ly:moment-grace`, both directly callable.

**Verified against**: `scm/lily/define-context-properties.scm` (`measurePosition`,
`measureLength` and related properties are moments); the probes above, reproduced as
`crates/lilyparse/src/music/moment.rs`'s unit tests and its `moment_oracle`-gated oracle
comparison against a real installation. `lilyparse::music::Moment` derives `Ord` on `(main,
grace)` in that field order for exactly this reason, and never constructs a positive-grace moment
in its own duration/grace-note arithmetic even though the type does not forbid one.

### music expression

The value produced by interpreting LilyPond input: a tree of typed music objects
(`SequentialMusic`, `SimultaneousMusic`, `NoteEvent`, `ContextSpeccedMusic`, …) with properties.
It is the intermediate representation between the parser and the [iterators](#iterator).

Note the layering: source text → music expression → contexts and engravers → grobs → stencils →
output. LilyForge's [compilation unit](#compilation-unit-lilyforge-term) is upstream of all of
this.

**Verified against**: `scm/lily/define-music-types.scm`, `scm/lily/define-music-properties.scm`.

### music function

A user-callable procedure written in Scheme that takes typed arguments and returns a
[music expression](#music-expression), defined with `define-music-function`. Music functions are
how LilyPond is extended, and they mean that **the meaning of a LilyPond file cannot in general be
determined without executing Scheme**.

This is a fundamental constraint on `lilyparse`: a native parser can always produce a tree, but it
cannot always know what that tree means. See [ADR-0002](adr/0002-native-rust-parser.md).

**Verified against**: `ly/music-functions-init.ly`.

### markup

A typesetting expression for text and symbols, written with `\markup`, evaluated to a
[stencil](#stencil). Markup has its own nested syntax and its own command set, effectively a
second language embedded in LilyPond.

**Verified against**: `scm/lily/define-markup-commands.scm`.

### markup command

One operation within [markup](#markup) — `\bold`, `\column`, `\hspace`, `\score` — defined with
`define-markup-command` and carrying a declared argument signature. The signature matters to
`lilyparse`, because markup commands have **variable arity** and the parser cannot bracket their
arguments without knowing it.

**Verified against**: `scm/lily/define-markup-commands.scm`.

### iterator

The object that walks a [music expression](#music-expression) in time order and dispatches events
to the [contexts](#context) that should hear them. Iterators are the bridge between the music tree
and the engraving process.

**Verified against**: `scm/lily/define-music-types.scm` (each music type names its iterator).

### translator

The general term for a plug-in attached to a [context](#context). An **engraver** is a translator
that produces notation; a **performer** is a translator that produces MIDI. Contexts declare
their type as `Engraver_group`, `Score_engraver` and so on.

**Verified against**: `ly/engraver-init.ly` (`\type Engraver_group`, `\type Score_engraver`);
`ly/performer-init.ly` for the MIDI side.

### `\override`

Sets a [grob property](#grob-property) for every grob of a given type created in a context from
this point onward: `\override Staff.NoteHead.color = #red`. The setting persists until
[`\revert`](#revert) or the end of the context.

The **context in which the override is issued matters** and is the most common source of overrides
that appear to do nothing: an override issued in `Voice` does not affect grobs created in `Staff`.
Diagnosing this is a stated `lilyls` feature (`LP0006`).

**Verified against**: LilyPond Learning Manual, *Tweaking output*; Notation Reference,
*Modifying properties*.

### `\tweak`

Modifies a [grob property](#grob-property) of **one specific object** by attaching the setting
directly to the music event, rather than to the context: `c4-\tweak color #red -\harmonic`.

Use `\tweak` when only one object must change and `\override` when a class of objects must. The
[Override Generator](#override-proposal-lilyforge-term) must choose correctly between them, and
that choice is part of what makes the generated code *minimal*.

**Verified against**: Notation Reference, *The \tweak command*.

### `\set`

Sets a [context property](#context-property): `\set Staff.instrumentName = "Violin"`. It does not
touch grobs. See the warning under [context property](#context-property).

**Verified against**: `scm/lily/define-context-properties.scm`; Notation Reference,
*Changing context properties on the fly*.

### `\revert`

Removes the most recent [`\override`](#override) for a property path, restoring the previously
effective value — which may be another override, not necessarily the
[grob description](#grob-description) default. Overrides therefore behave as a **stack per
property path**, and a [provenance chain](#provenance-chain-lilyforge-term) must model that stack
rather than a single winning value.

**Verified against**: Notation Reference, *The \override command*.

### `\once`

Prefix restricting an `\override` or `\set` to the current musical moment only:
`\once \override NoteHead.color = #red`. Equivalent to an override immediately followed by a
revert, and usually the correct output of the Override Generator when the user's intent is local.

**Verified against**: Notation Reference, *The \override command*.

### prefatory matter

The material printed at the start of a [system](#system) before the music proper: clef, key
signature, time signature, instrument name, brackets. It lives in
[non-musical columns](#non-musical-column) and is aligned across staves by `Score`.

**Verified against**: `ly/engraver-init.ly:731-736` — the `Score` context description states that
it "makes sure that items such as clefs, time signatures, and key-signatures are aligned across
staves".

### line breaking

The global optimisation that chooses where each [system](#system) ends. LilyPond evaluates
candidate break points at [non-musical columns](#non-musical-column), weighing spacing quality
against the penalties and permissions declared there, and minimises a cost over the whole score.

**Because the decision is global, a local change can move a break many pages away.** Explaining
"why did this line break move?" therefore requires the whole solution, not the neighbourhood of
the break, which is why `grobtrace` treats it as an analysis over collected data rather than a
local query.

**Verified against**: `scm/lily/define-grob-interfaces.scm:499` (`line-break-permission`,
`line-break-penalty` on `non-musical-paper-column-interface`).

### page breaking

The analogous global optimisation choosing which [systems](#system) go on which page, driven by
`page-break-permission` and `page-break-penalty` and by vertical spacing. Several algorithms
exist and are selected by the `page-breaking` `\paper` variable.

**Verified against**: `scm/lily/define-grob-interfaces.scm:499`;
`scm/lily/define-paper-variables.scm`.

### output backend

The component that turns [stencils](#stencil) into a concrete output format. The reference
installation offers three, selected with `-dbackend`:

| Backend | Value | Note |
|---|---|---|
| PostScript | `'ps` | Default. Feeds PDF generation via Ghostscript. |
| Cairo | `'cairo` | Alternative rasteriser and PDF producer. |
| SVG | `'svg` | The only backend that groups output per grob. |

The SVG backend is LilyForge's inspection substrate; see
[ADR-0007](adr/0007-svg-primary-backend.md). The decisive reason is stated under
[`output-attributes`](#output-attributes).

**Verified against**: `lilypond -dhelp` — "backend ('ps) Select backend. Possible values are
'ps', 'cairo', and 'svg'."

### point and click

The feature that embeds a link from each printed object back to the source location that caused
it, enabled by the `-dpoint-and-click` option, **on by default**. It may be a boolean, a single
event class symbol, or a list of event classes, which narrows which objects get links.

**Verified against**: `lilypond -dhelp` — "point-and-click (#t) Add point & click links to PDF and
SVG output"; the three accepted value shapes at `scm/lily/output-svg.scm:452-459`.

### textedit URI

The URI form used by [point and click](#point-and-click) to name a source position. In the SVG
backend it is emitted as:

```text
textedit://FILE:LINE:CHAR:COLUMN
```

**Commonly misunderstood, and a real hazard.** The four fields are not what they look like. They
come from `ly:input-file-line-char-column`, and the third and fourth are *different* quantities.
`CHAR` **sounds** byte-shaped and is not: it was re-verified empirically against real SVG output
(GNU LilyPond 2.26.0, `docs/POSITION-ENCODING.md` §6.2, §6.6) and it is a **0-based Unicode
code-point** index within the line, the same unit a diagnostic's own column is measured in (§6.1) —
not a byte offset, despite the name. `COLUMN` is `CHAR` **plus one**, still code points. `FILE` is
made absolute against the current working directory if the source path was relative, and is
percent-encoded.

An editor that treats `CHAR` as a character index, or as a UTF-16 code-unit index, will place the
cursor in the wrong place on any line containing non-ASCII text — which in practice means any score
with accented lyrics. Normalising these units is a named responsibility of `lilybuild`, using the
encoding conversions in `lilycore::text`.

**Verified against**: `scm/lily/output-svg.scm:463-475` — the `format` call emitting
`textedit://~a:~a:~a:~a` from `(ly:input-file-line-char-column music-origin)` with
`(1+ (cadddr location))` as the final field; the PostScript equivalent at
`scm/lily/output-ps.scm:236`.

### `output-attributes`

The [grob property](#grob-property) holding an alist of attributes to be written into the output
file. **In the SVG backend the attributes are assigned to a `<g>` group containing all of the
stencils that make up that grob.**

The documented example is exact:

```text
'((id . 123) (class . foo) (data-whatever . "bar"))
```

produces

```text
<g id="123" class="foo" data-whatever="bar"> … </g>
```

**This property is the technical foundation of the entire LilyForge inspection story.** It is the
officially supported mechanism — not a hack, not an internal — by which a Rust program can
correlate an element in the rendered SVG with the grob that produced it. Without it there is no
Grob Inspector, no geometry overlay and no property provenance from a click.

**In the PostScript backend, setting `output-attributes` has no effect**, because PostScript
offers no way to group items. That single sentence is the reason
[ADR-0007](adr/0007-svg-primary-backend.md) chooses SVG as the inspection substrate.

**Verified against**: `scm/lily/define-grob-properties.scm:883-898` — the full property
documentation, including the example above and the PostScript limitation;
`scm/lily/define-stencil-commands.scm:63`.

### `after-line-breaking`

A grob property documented as a **dummy property, used to trigger a callback**: assigning to it
causes a procedure to run after [line breaking](#line-breaking) has been decided.

This is the point in the pipeline at which a grob's geometry is final — its system is known, its
broken pieces exist, its offsets are resolved. It is therefore the hook at which the
[probe](#probe-lilyforge-term) collects geometry. `before-line-breaking` is the symmetric hook that
fires earlier, when geometry is not yet final.

**Verified against**: `scm/lily/define-grob-properties.scm:41` (`after-line-breaking`), line 114
(`before-line-breaking`).

### unpure/pure containers

A pair of callbacks bundled together with `ly:make-unpure-pure-container`, used where LilyPond
must estimate a value *before* line breaking and compute it exactly *after*. The **pure** callback
gives a cheap estimate that must not trigger further layout; the **unpure** callback gives the
real answer.

**Commonly misunderstood**: reading such a property does not yield a value but a container, and
the value you get depends on *when* you ask. Any LilyForge code reporting a property value must
say which of the two it obtained, or it will report figures that disagree with the printed output.

**Verified against**: `scm/lily/define-grobs.scm` — `ly:make-unpure-pure-container` used for
`horizontal-skylines` (lines 42, 64), `Y-offset` (lines 723, 1247), `Y-extent` (line 893) among
others.

### `\displayMusic`

A music function that prints the internal [music expression](#music-expression) for a piece of
input, in a form that can be read back. It is the ground truth against which `lilyparse`'s semantic
model is tested: if our understanding of a construct disagrees with `\displayMusic`, our
understanding is wrong.

**Verified against**: `ly/music-functions-init.ly:588` (`displayMusic =`), calling
`display-lily-music` at line 585; implementation in
`scm/lily/define-music-display-methods.scm` and `scm/lily/display-lily.scm`.

### `convert-ly`

The official tool that rewrites LilyPond source written for an older version to the current
syntax, driven by the `\version` statement in the file. It ships alongside the `lilypond`
binary.

LilyForge invokes it (never reimplements it), shows a diff and keeps a backup; see
`lilybuild::version`.

**Verified against**: present as `/opt/homebrew/bin/convert-ly` in the reference installation.

---

## LilyForge terms

These are our terms. Where one shadows a LilyPond concept, the entry says exactly how it differs.

### toolchain (LilyForge term)

A discovered, verified LilyPond installation: the path to the binary, its version, its Guile
version, the resolved data tree, the set of capabilities probed from it, and the path to
`convert-ly`. Several toolchains may be known at once; a project selects one.

A toolchain is a **fact about the machine**, discovered at runtime, never hard-coded. Owned by
`lilytool`.

**See also**: [probe](#probe-lilyforge-term), which is unrelated despite the similar wording.

### project (LilyForge term)

A unit of work: a set of source files with one or more [entry points](#entry-point-lilyforge-term)
and a configuration, described by a `lilyforge.toml` manifest — or inferred, when a user simply
opens a folder. Owned by `lilyproject`.

### workspace (LilyForge term)

A collection of [projects](#project-lilyforge-term) opened together, with shared settings and a
shared index. Deliberately the same concept as an editor workspace; **unrelated** to a Cargo
workspace, though LilyForge's own repository happens to be one.

### entry point (LilyForge term)

A source file that is meant to be passed to `lilypond` directly, as opposed to one that is only
ever `\include`d. The distinction drives what gets built, what gets indexed as a
[compilation unit](#compilation-unit-lilyforge-term), and what the Project Explorer highlights.

### compilation unit (LilyForge term)

An [entry point](#entry-point-lilyforge-term) together with the transitive closure of its
`\include` directives: the complete set of files that one invocation of `lilypond` will read.

This is the scope over which names resolve, over which symbols are indexed, and to which
diagnostics are attributed. One file may belong to several compilation units, and a diagnostic
raised while compiling one unit must be reported against the file that actually contains the
offending text, not against the entry point.

### include graph (LilyForge term)

The directed graph of `\include` relationships across a [workspace](#workspace-lilyforge-term),
with resolution following LilyPond's own search order: relative to the including file, then the
`-I` include paths, then the toolchain data tree. It may contain cycles, which are reported as
diagnostics rather than causing a hang. Owned by `lilyproject`.

### build profile (LilyForge term)

A named, reusable set of build settings — output formats, [output backend](#output-backend),
`-d` options, include paths, resolution — that resolves to a validated `lilypond` command line.
Options are checked against the capabilities of the selected
[toolchain](#toolchain-lilyforge-term) before use, so an unsupported flag is a typed error and
never an obscure LilyPond failure.

### artifact (LilyForge term)

A file produced by a build — PDF, SVG, PNG, MIDI, log, or a
[grob manifest](#grob-manifest-lilyforge-term) — together with its metadata: which build produced
it, from which inputs, when, and under which
[build cache key](#build-cache-key-lilyforge-term).

### build cache key (LilyForge term)

The content-addressed identity of a build: a hash over the contents of the whole `\include`
closure, the LilyPond version, and the effective command-line arguments. Equal keys mean the
outputs are reusable; a changed key means a rebuild.

The key must cover *everything that can change the output*. Anything omitted becomes a stale-cache
bug that is extremely hard to diagnose, so the exact inputs to the hash are documented and tested
(`lilybuild::cache::BuildCacheKey`).

### probe (LilyForge term)

The Scheme instrumentation layer under `crates/groblens/probe/`, loaded into LilyPond's own Guile
interpreter during an instrumented build. It assigns a [grob id](#grob-id-lilyforge-term) to each
grob, writes it into [`output-attributes`](#output-attributes) so it appears in the SVG, collects
geometry and properties at [`after-line-breaking`](#after-line-breaking), and emits a
[grob manifest](#grob-manifest-lilyforge-term).

**Non-negotiable invariant**: an instrumented build must produce **byte-identical layout** to an
uninstrumented one. See [ADR-0006](adr/0006-scheme-probe.md).

The probe is `GPL-3.0-or-later`, unlike the Rust crates; see [LICENSING.md](LICENSING.md).

**Not to be confused with** capability probing in `lilytool`, which asks a LilyPond binary what
options it supports. When ambiguity is possible, write "the Scheme probe" or "capability
probing".

### grob manifest (LilyForge term)

The versioned data file emitted by the [probe](#probe-lilyforge-term) during a build: one record
per grob, carrying its [grob id](#grob-id-lilyforge-term), type, interfaces, causing engraver,
system and page, geometry, and a [property snapshot](#property-snapshot-lilyforge-term).

It is parsed by a streaming, resilient Rust reader: a truncated manifest from a failed build must
still yield everything written before the failure.

### grob id (LilyForge term)

The identity assigned to a grob by the [probe](#probe-lilyforge-term), used to correlate a manifest
record with an SVG element and to preserve a user's selection across a rebuild.

The constraints it must satisfy are stated in [ARCHITECTURE.md](ARCHITECTURE.md) §6.3, and the
design is `groblens::manifest::GrobId`. In particular a grob id must cope with one
[spanner](#spanner) becoming several broken pieces, and must remain meaningful after an edit that
shifts every byte offset in the file.

### overlay primitive (LilyForge term)

One declarative drawing instruction produced by `groblens` for the GUI to render over the score
preview: an extent box, a reference-point marker, a skyline outline, a parent-relationship arrow.
Primitives carry coordinates already converted to the preview's coordinate space.

The frontend draws primitives and **computes nothing**; this is the concrete enforcement of
[ADR-0004](adr/0004-logic-in-rust.md) in the most tempting place to violate it.

### overlay scene (LilyForge term)

A viewport-culled collection of [overlay primitives](#overlay-primitive-lilyforge-term), organised
into semantic layers that the user can switch on and off independently.

### source map (LilyForge term)

The bidirectional correspondence between source positions and output objects: source span → grob
ids, and grob id → source span. It is built from the [grob manifest](#grob-manifest-lilyforge-term)
and the [textedit URIs](#textedit-uri) in the SVG, and it works across `\include` boundaries.

The relation is many-to-many in both directions: one note can cause many grobs, and one grob can
have contributions from several source locations.

### property snapshot (LilyForge term)

The observed values of a grob's properties at collection time, each classified against the
[grob description](#grob-description) default as *default*, *modified*, or *computed by callback*
— and, where the value came from an [unpure/pure container](#unpurepure-containers), which of the
two was read.

### provenance chain (LilyForge term)

For one property of one grob, the ordered record of every source that contributed to its final
value — grob description default, `\override` with its real context scope and its
`file:line:column`, `\tweak`, `\set`, callback, engraver assignment — stating which value won and
why.

Producing this requires joining runtime data from the [probe](#probe-lilyforge-term) with the static
semantic model from `lilyparse`. It is the deepest integration point in the ecosystem
(`grobtrace::provenance`) and the answer to the question that motivates the whole project.

### override proposal (LilyForge term)

Generated LilyPond source that would achieve a desired visual change, together with the reasoning
behind it: the chosen form (`\once \override` / `\override` / `\tweak` / a `\layout` block), the
context it must be issued in, the property path, the computed insertion point, and a diff.

A proposal is **minimal** — the smallest correct change — and **verified** by recompiling and
confirming the intended effect actually occurred.

### trace event (LilyForge term)

One record in the stream emitted by the extended probe during an instrumented build: grob created,
property read, callback invoked. Collection is filtered, because tracing everything on a large
score costs more than it is worth.

### diagnostic code (LilyForge term)

A stable identifier for one class of problem, in the form `LP0001`, carried by every
**Diagnostic** whatever its origin — parser, semantic analysis, or the LilyPond compiler.

Codes are permanent: a code, once assigned, is never reused for a different meaning, so that users
and scripts can rely on them. The catalogue lives in `docs/DIAGNOSTICS.md`.

---

## Terms to verify

Empty — every entry that once carried a `TO VERIFY` marker has been resolved and cited. The
[moment](#moment) entry's grace-component question, the table's only occupant, was closed out
empirically.

Every LilyPond term in this document was read from the reference installation or from the
official manuals, as cited in its entry.
