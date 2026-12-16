# The Scheme probe: empirical record

> **Measured 9–19 August 2026.** Figures and findings are those of that date.

> **Purpose**: record every empirical finding the probe made while building
> `crates/groblens/probe/` and its Rust consumers, with the method that established it — in the
> same evidence-citation style `docs/LILYPOND-GRAMMAR.md` and `docs/GLOSSARY.md` already use.
> **Audience**: anyone extending the probe, regenerating it for a new LilyPond version, or trying
> to understand why a design decision here was taken.

Measured on GNU LilyPond 2.26.0 (Homebrew, macOS) and 2.24.4 (a portable build), on this machine,
by running `cargo xtask gen-probe` and by small scratch fixtures compiled directly against
both installations. Re-verify on a different machine before trusting a claim here unchanged.

---

## 1. The mechanism holds — the non-negotiable invariant

ADR-0006's invariant — an instrumented build's non-SVG output is byte-identical to an
uninstrumented one — **holds**, measured with `cmp` on real `-dbackend=ps --formats=ps` output,
for every fixture that compiled cleanly in a sweep of the fixture corpus (`fixtures/manifest.toml`)
on both LilyPond 2.26.0 and 2.24.4. Reaching that state required three tier-1 narrowings and
one grob-type exclusion, all recorded in §4 below — the mechanism as first
designed (three-property overrides plus `output-attributes`) was **not** sufficient
by itself; each narrowing was found by bisecting a real byte-level PostScript diff back to a
specific Scheme expression, never assumed.

`crates/groblens/tests/invariant.rs` is the permanent, automated form of this check — it runs
against whichever toolchain `lilyfixtures::require_lilypond` discovers on the executing machine
(this repository's convention for every `require_lilypond`-gated test, not specific to this one).
On this machine that is 2.26.0; the 2.24.4 run recorded above was performed with the same method,
manually, against the portable installation directly, and both are what this section's claim rests
on.

## 2. `GrobId`, resolved

The six constraints `docs/ARCHITECTURE.md` §6.3 named are satisfied as follows, each field
populated by a mechanism measured directly rather than assumed:

| Field | Source | Why not the obvious alternative |
|---|---|---|
| `grob_type` | `(assq-ref (ly:grob-property grob 'meta) 'name)` | — |
| `context_path` | A Score-consisted acknowledging engraver, `ly:translator-context` | No direct grob→context accessor exists (§3.1) |
| `moment` | A grob's own `'when` property, or its nearest X-axis ancestor's | **Not** `measurePosition` — see §3.2 |
| `ordinal` | A counter keyed by `(type, context_path, moment, piece)` | As sketched |
| `piece` | `ly:grob-original` + `ly:spanner-broken-into` + list position | See §3.3 |

### 2.1 The `UNATTACHED_CONTEXT` fallback

Not every grob is announced through the acknowledger the context-path mechanism relies on.
Measured directly (`StaffSymbol`, `Clef`, `TimeSignature`, and a piece's *final* `BarLine` in a
`StaffGroup` fixture): these are created via a path that bypasses the normal announce-to-ancestor
broadcast. When the acknowledger table has no entry for a grob, `groblens::manifest::GrobId`'s
`context_path` is exactly `["(unattached)"]` (`UNATTACHED_CONTEXT`) — never a fabricated value —
and disambiguation among such grobs falls entirely to `ordinal`. This is §6.3 constraint 6
("degrading honestly") applied directly.

### 2.2 The `Score` context's id cannot be trusted, and neither can an implicitly created context's

`ly:context-id` on the `Score` context of a bare `\score { ... }` block (no explicit `\new Score =
"id"`) reports its own source syntax token — observed, literally, the four-character string
`"\new"` — rather than an empty string like every other unnamed context. The same was observed for
an *implicitly* created `Staff`/`Voice` (a bare `{ music }` with no explicit `\new Staff`). A real,
user-assigned id (`\new Voice = "one"`) is always a plain identifier and never starts with a
backslash, which is the general signal `lilyforge-context-segment` uses to distinguish the two —
not a hand-picked list of affected context types. **Accepted limitation**: a file with more than
one `\score` block gets indistinguishable `"Score"` segments across blocks; `context_path` alone
cannot disambiguate which movement a grob belongs to. No attempt was made to fix this in this
generation of the probe — see §6.

### 2.3 Broken-spanner behaviour, measured directly

For `Slur`, `Beam`, `Tie` and `Hairpin`, each forced across a `\break`
(`fixtures/overrides/spanner-broken-across-line.ly`): **the `after-line-breaking` callback fires
once per broken piece, never once for the logical spanner.** `(ly:spanner-broken-into grob)` on a
*piece* is always the empty list — it is populated only on `(ly:grob-original grob)`, the pre-break
spanner — so a piece's `piece` index is `(list-index (lambda (g) (eq? g grob)) (ly:spanner-broken-into
(ly:grob-original grob)))`. An **unbroken** spanner's `ly:grob-original` is not `#f` but the grob
itself (`eq?` to `grob`), which is why the piece computation explicitly excludes that case rather
than trusting "is `ly:grob?`" alone.

### 2.4 A broken piece is invisible to the context-stamping acknowledger — use its original's

A broken spanner's individual piece is a clone object created during break-substitution, itself
never passed through the announce/acknowledge broadcast the context-stamping engraver relies on —
measured directly: a `Slur`/`Hairpin` forced across a `\break` always missed the acknowledger table
on the piece itself. Its `ly:grob-original`, the pre-break spanner, *was* announced normally, so
`lilyforge-probe` falls back to the original's stamped path when the piece's own lookup misses —
exact, not approximate, since a piece's logical identity genuinely is its original's.

## 3. Corrections to this module's own suggested mechanisms

### 3.1 There is no direct grob→context accessor

`(ly:grob-property grob 'context)` (tried first, the obvious guess) returns `#f` for every grob —
there is no such property. The mechanism that works: consist an engraver
(`Lilyforge_stamp_engraver`) once, at `\Score`, with an `acknowledgers` clause for
`grob-interface` (every grob's base interface). LilyPond's announce/acknowledge protocol broadcasts
a newly created grob up through every **ancestor** context's engravers, not only the context that
created it — measured directly: a single Score-level acknowledger sees grobs from every `Voice`,
`Staff` and `Lyrics` context in the whole tree, the same "one override reaches every context"
behaviour this module's own analysis already established for `after-line-breaking` itself, just
via a different mechanism (property inheritance there, announce broadcast here).

**Timing matters.** A context object is still `ly:context?` true long after interpretation
finishes (something else keeps it alive), but its **parent link is already severed** by the time
`after-line-breaking` fires: `(ly:context-parent ctx)` on a live context silently returns `#f`
instead of its real parent, at that point. The path must therefore be walked and flattened to
plain strings **at acknowledge time** (while parent links are still valid), never deferred.

### 3.2 `moment` must come from `'when`, not `measurePosition`

This work's own analysis proposes `ly:context-property context 'measurePosition`.
**`measurePosition` resets to zero at every bar line** — beat one of bar one and beat one of bar
five report the identical value. Two musically distinct notes with the same type, context and
`ordinal` would collide. `ProbeMoment` is instead read from a grob's own `'when` property, or — for
a grob (`NoteHead`, `Stem`, ...) that does not carry one directly — its nearest X-axis parent that
does (a `PaperColumn`), found by a bounded recursive walk. This is the moment's `main` part;
`grace` mirrors it via `ly:moment-grace`. Verified: `'when` never resets and increases
monotonically across the whole timeline, unlike `measurePosition`.

### 3.3 Page number cannot be known at `after-line-breaking` time — not anticipated

**LilyPond's page-breaking pass runs after every grob's `after-line-breaking` has already fired**
for the whole book — tried several `page-number`-shaped grob properties directly and found none set
at this point in the pipeline; `page-number` is a property of a *page* object (`page.scm`), set
long after layout, never of a grob. `groblens::manifest::GrobRecord::page` is therefore always
written as `0` by the probe. `crate::svg::SvgIndex::by_page`, built from the real per-page SVG
files (`lilybuild`'s one-file-per-page artefact naming), is the
authoritative source of page assignment — not this field. `system` is a **global**, book-wide
ordinal (first-seen order of distinct `ly:grob-system` objects), not page-relative, for the same
reason.

## 4. The tier-1 narrowings — everything dropped, and why

Each of the following was found by bisecting a real, byte-level PostScript difference (never
assumed from first principles) between an instrumented and uninstrumented build of the same
fixture. The bisection method throughout: comment out one collection point, recompile both sides,
`cmp`; repeat with a smaller change until the diff disappears.

### 4.1 `X-extent`/`Y-extent` — dropped, then recovered non-forcing

**The original finding, still true of a plain read.** Reading either plainly via
`ly:grob-property grob 'X-extent` at `after-line-breaking` time perturbed real output on **both**
supported versions — a vertical shift in lyric baselines, isolated by bisection to this call
specifically. Many grob properties, extents included, are unpure/pure-container-backed
(`docs/GLOSSARY.md`'s own entry): "the pure callback gives a cheap estimate that must not trigger
further layout"; reading one plainly forces evaluation, and — this is the part the glossary entry
warns about and this bisection confirms concretely — *when* that evaluation happens changes the
result.

**The follow-up.** `docs/GROBTRACE.md` §3 had already measured that
`ly:grob-property-data` — the *raw, non-forcing* slot accessor, as opposed to `ly:grob-property` —
does not force evaluation and left real PostScript output byte-identical, for the trace
extension's own property observation. That technique had never been tried specifically for
`X-extent`/`Y-extent`, despite `RawGeometry::x_extent`'s own doc comment naming it as the concrete
follow-up. It was tried, and measured safe:

- **Controlled fixture first** (`\addlyrics { These four syl -- la -- bles }`, the same fixture
  whose lyric-baseline shift originally exposed the plain-read perturbation): `after-line-breaking`
  overrides on `NoteHead`, `Stem`, `LyricText`, `LyricExtender`, `LyricHyphen` reading
  `(ly:grob-property-data grob 'X-extent)`/`'Y-extent` and discarding the result (a pure read, no
  `ly:grob-set-property!`), compiled with `-dbackend=ps --formats=ps
  -dinclude-settings=<probe-fragment>` against the identical entry file (never a second file with a
  different name — that would shift point-and-click line numbers and produce a false diff) —
  **byte-identical** to the uninstrumented compile.
- **Full fixture corpus**: the same non-forcing read wired into `xtask/src/command/gen_probe_core.scm`'s
  `lilyforge-extent-pair`, the probe regenerated for the installed LilyPond 2.26.0
  (`cargo xtask gen-probe`), and `crates/groblens/tests/invariant.rs` — the permanent, authoritative
  gate, §1 above — run against the **entire** fixture corpus: **byte-identical**, no exceptions.
- **What the raw slot actually holds, measured**: a plain, resolved `(negative . positive)` pair
  for `NoteHead`'s and `LyricText`'s own `X-extent`/`Y-extent`, and `Stem`'s `X-extent`, at
  `after-line-breaking` — the engine had already forced and memoised these by the time this probe's
  hook runs, so the non-forcing read simply reports what is already decided. Still an unresolved
  procedure or `ly:unpure-pure-container?` value for `Stem`'s own `Y-extent` and for
  `LyricHyphen`'s `X-extent`/`Y-extent` — genuinely not yet computed at this hook, correctly
  reported as absent rather than forced.

`RawGeometry::x_extent`/`y_extent` are `Some((negative, positive))` when the raw slot was already
resolved, `None` when it was not — a real, per-grob-type split, never a blanket placeholder and
never a forced guess. `lilyforge-extent-pair` in `xtask/src/command/gen_probe_core.scm` (and the
regenerated `crates/groblens/probe/lilyforge-2.26.ly`) is the implementation; §4.2 below records
the sibling finding for offset, measured safe by the identical method but not yet wired in.

### 4.2 `X-offset`/`Y-offset` (`ly:grob-relative-coordinate`) — dropped; closed a different way, not by wiring the raw slot

**The original finding.** Calling `ly:grob-relative-coordinate grob (ly:grob-system
grob) X` (or `Y` — isolated to hold on either axis alone) at `after-line-breaking` time perturbed
real output on both versions, the same lyric-baseline shift as §4.1's own plain-read finding.
`RawGeometry::x_offset`/`y_offset` remain always `0.0` — this specific computation is still never
called.

**The follow-up, same method as §4.1.** `ly:grob-relative-coordinate` and
`ly:grob-property-data grob 'X-offset` are different things: the former *computes* a position
relative to a chosen ancestor, walking (and potentially forcing) the parent chain; the latter is a
raw peek at this grob's own `X-offset`/`Y-offset` slot — the field `groblens::model::GrobTree`'s
own absolute-position composition is designed to consume, one per-node contribution at a time.
Measured on the same controlled `\addlyrics` fixture (`X-extent`/`Y-extent`/`X-offset`/`Y-offset`
all read together): reading `X-offset`/`Y-offset` via `ly:grob-property-data` is **also
byte-identical** there. **This is a smaller claim than §4.1's**: it was not additionally wired into
`gen_probe_core.scm` and re-run against the full fixture corpus the way extent was — the full-corpus
`crates/groblens/tests/invariant.rs` gate, this pass, only ever exercised the extent change, since
`lilyforge-offsets` was left unmodified. The raw slot's actual content, measured on the same
controlled fixture: an unresolved procedure for every grob type tried (`NoteHead`, `Stem`,
`LyricText` — e.g. `ly:note-head::stem-x-shift` for `NoteHead`'s own `X-offset`) except
`LyricText`'s own `Y-offset`, observed `()` (unset). Offset is therefore markedly *less* often
resolved at this hook than extent is.

**Left unwired this pass, deliberately, not because it is unsafe.** `RawGeometry::x_offset`/
`y_offset` are a plain `f64` on the wire, not `Option<f64>` — carrying a genuine "unresolved" state
needs a manifest field-type change (and a `manifest::parse` update to accept it) this pass did not
make, for a property that — per the measurement immediately above — resolves at this hook far less
often than extent does, so the value delivered per line of migration is markedly lower.

**Closed a different way, and never wired.** The concrete next step this
section used to name (`RawGeometry::x_offset`/`y_offset` → `Option<f64>`, wire the raw-slot read
into `gen_probe_core.scm`) turned out to be the wrong fix to chase: the raw probe slot is
unresolved for most grob types at this hook regardless (measured above), so wiring it would have
delivered `None` for most grobs, not a real position. `GrobTree::apply_svg_positions` closes the
practical gap a different way instead: correlating the real, already-rendered position in from
this build's own SVG output (`crate::svg::SvgIndex`'s composed transform, §6.1), which needs no
raw-slot resolution at all, since it is simply what LilyPond actually drew. See §6.1 for a real,
separately-confirmed empirical finding this fix depended on (the `data-grob-*` tag sits on an
*untransformed* wrapper, not the positioned element itself). The raw-slot plumbing this section
originally described remains unimplemented and is no longer the recommended path.

### 4.3 The full property snapshot — dropped

The largest narrowing. Iterating `all-user-grob-properties` (LilyPond's own complete property
vocabulary — the same binding `xtask gen-builtins` reads for the same never-hand-transcribe reason)
and reading each one back, exactly as the probe specifies,
perturbed real output on both versions — and this persisted even with §4.1 and §4.2 already
excluded, which is what proved the effect was not confined to the handful of properties named
above. A great many grob properties are unpure/pure-container-backed or otherwise callback-driven,
and there is no cheap, principled way to name every safe one from outside LilyPond's own source.
Per ADR-0006's own ordering ("a smaller honest dataset is acceptable; a complete corrupted one is
not"), `GrobRecord::properties` is always empty. `PropertyValue` and the field's shape are kept,
unremoved, so a future, genuinely non-forcing read — or ADR-0006's tier-2 two-pass build — can
populate them without changing the wire format or the Rust types.

### 4.4 `BarNumber`, `MetronomeMark`, `VoltaBracketSpanner` — never instrumented at all

The one narrowing that is not about *reading* anything: merely **overriding**
`after-line-breaking` on any of these three grob types — confirmed with a genuine no-op callback
body, to isolate the effect from every other change this probe makes — perturbed real output.
`BarNumber` and `MetronomeMark` were found by binary-searching the full 167-type override list
against a real byte diff on `fixtures/generated/multi-movement.ly`; `VoltaBracketSpanner` the same
way against `fixtures/syntax/repeats.ly` (a `\repeat volta` fixture, absent from the smaller set
used to find the first two — **exactly what the full corpus-wide sweep is for**: it is what
caught this one, where a hand-picked sample of fixtures would not have). All three are
auto-positioned, `outside-staff-interface` grobs; the most likely explanation is that LilyPond's
own outside-staff placement heuristic for exactly this class reacts to the mere presence of a
grob-level override, independent of what it does — the mechanism was not chased further once each
exclusion was confirmed safe. `xtask`'s `NEVER_INSTRUMENT` constant names all three; `cargo xtask
gen-probe` skips generating an override line for any of them, for every LilyPond version. **A
future LilyPond release adding a new grob type with the same sensitivity is not protected by this
list** — the corpus-wide gate is what actually catches that on the next regeneration, not this
list's completeness.

### 4.5 What survived instrumentation

`GrobId` (all five fields), `interfaces`, `cause_context` (best-effort — see §5), `system` (a
global ordinal, §3.3), and `output-attributes` itself (documented safe on the PostScript backend by
LilyPond's own property documentation, and confirmed empirically throughout this whole exercise).

## 5. `cause_context` is best-effort, not authoritative — and how it was read wrong

`(ly:grob-property grob 'cause)` is a `Stream_event`/`Prob` for most grobs, occasionally another
`Grob` (a `Stem`'s cause is its `NoteHead`), or absent. There is no direct "originating context"
accessor on either shape, and neither the event name nor a causing grob's type name *is* "which
context" — `GrobId.context_path` already answers that with more precision. `cause_context` is kept
as a secondary, best-effort field exactly because of this — not the authoritative "which context"
answer the probe might suggest it is.

### 5.1 A `Stream_event`'s name is not `(ly:event-property cause 'name)`

This section previously asserted that `ly:event-property cause 'name` "gives the *event* name
(`NoteEvent`)". **It does not, and the field was empty for every event-caused grob because of it.**
Measured directly on LilyPond 2.26.0, at the probe's own `after-line-breaking` hook:

```
NoteHead | ly:stream-event? cause = #t | (ly:event-property cause 'name) = ()
```

`'name` is simply not a property of a `Stream_event`; it is a property of the event's `music-cause`
`Music` object. The old `(if (null? name) #f …)` guard therefore fired on every single event, and
`lilyforge-cause-context-name` returned `#f` every time. The visible consequence, confirmed against
a real manifest built from `fixtures/projects/manifest-full` before the fix: of 45 records, **not
one** carried an event name — every populated `cause` was a grob type name from the `ly:grob?`
branch (`Stem`, `StemStub`, `NoteColumn`, `NoteSpacing` → `"NoteHead"`), and all four `NoteHead`
records carried `(cause . #f)`.

The fix reads where the name actually lives, with a class-list fallback for an event LilyPond
synthesised with no music cause at all:

```scheme
(let ((music (ly:event-property cause 'music-cause)))
  (or (and (ly:music? music) (lilyforge-cause-name (ly:music-property music 'name)))
      (let ((classes (ly:event-property cause 'class)))
        (and (pair? classes) (lilyforge-cause-name (car classes))))))
```

Measured on a fixture covering notes, a rest, a slur, a hairpin, a tie, lyrics and a bar line, this
resolves `NoteEvent`, `RestEvent`, `SlurEvent`, `CrescendoEvent`, `TieEvent` and `LyricEvent` —
and, through the fallback only, `reference-time-signature-event` for a `TimeSignature`. That last
one is a lower-cased *class* name rather than a `Music` name, reported exactly as read and not
dressed up to look like the others: it is what LilyPond has, and the two forms are distinguishable
by their casing. Rebuilding that same fixture manifest turns its four `(cause . #f)` `NoteHead` records into four
`(cause . "NoteEvent")` ones and its one `TimeSignature` record into the fallback's
`"reference-time-signature-event"`; every record whose cause was genuinely absent (`BarLine`,
`Clef`, `PaperColumn`, `System`, …) or already grob-derived is unchanged.

This is a read of the *cause*'s own prob/music properties, never of the probed grob — the same
class of read the old code already made, so §4's forcing hazard does not apply. The corpus-wide
byte-identical gate (`crates/groblens/tests/invariant.rs`) passes unmodified with it.

### 5.2 An unset name reached the wire as the *string* `"#f"`

A second, independent defect in the same procedure: the `ly:grob?` branch formatted its result with
a bare `(format #f "~a" …)`, and `(format #f "~a" #f)` produces the two-character string `#f`. When
a causing grob's `meta` alist had no `name` entry, that string was written to the manifest and
`manifest::parse` read it back as an ordinary, plausible-looking cause name. Observed in the same
real manifest: four `BreakAlignGroup` records carrying `(cause . "#f")` — quoted, a string, next to
the genuinely-absent `(cause . #f)` of their neighbours. Both branches now go through
`lilyforge-cause-name`, which maps `#f` and `'()` to a real `#f` before any formatting happens; the
rebuilt manifest carries `(cause . #f)` for those four records.

## 6. SVG transform forms, verified against real output

`scm/lily/output-svg.scm` (both installations) emits exactly three transform function forms:
`translate(x, y)`, `scale(sx, sy)`, `rotate(angle, cx, cy)` — confirmed both by reading the
backend's own source and by grepping real SVG output from several corpus fixtures, which never
shows a bare `matrix(...)`. `crate::svg::parse::Affine2` nonetheless implements general 2×3 affine
composition, per the instruction, so a future backend change is not silently mishandled.

### 6.1 `output-attributes` tags an outer, *untransformed* wrapper — the real position is a descendant, confirmed directly

Found while wiring real absolute positions into the Geometry Overlay (§4.2's own gap, closed
differently than that section's own "next step" — see there). A naive read of
`SvgElement::transform` — the `data-grob-*`-tagged `<g>`'s own composed transform, nothing more —
resolves to `(0, 0)` for **every** grob in a real build, confirmed directly against a real,
instrumented single-note score's SVG output (`lilyforge build --instrumented`, LilyPond 2.26.0),
not assumed:

```text
<g data-grob-type="NoteHead" data-grob-ctx="Voice/Staff/Score" ...>
<a style="color:inherit;" xlink:href="textedit:///.../score.ly:2:2:3">
<g transform="translate(25.6567, 18.1906)">
<path transform="scale(0.0040, -0.0040)" d="M0 -46c0 91 116..." fill="currentColor"/>
</g></a></g>
```

The `data-grob-type` attribute sits on the *outermost* `<g>`, which carries no `transform` of its
own; the real, page-absolute position is one or two wrapper levels deeper (through a
`textedit:`-carrying `<a>` with no transform either), on the first `<g transform="translate(...)">`
LilyPond actually draws the stencil in. Confirmed consistent across every grob type sampled in the
same fixture — `NoteHead`, `Clef`, `TimeSignature`, `Stem`, and the multi-piece `LedgerLineSpanner`/
`StaffSymbol` (several sibling positioned `<g>`s, one per piece, under one untransformed tagged
wrapper) — not a `NoteHead`-specific quirk. `crate::svg::index::find_first_positioned_descendant`
is the fix: a bounded, breadth-before-depth search of the tagged element's own subtree for the
first descendant that carries a `transform`, stopping there (never descending into *that*
element's own children — a `<path transform="scale(...)">` immediately inside it is glyph-local
font scaling, not position). A grob whose subtree has no positioned descendant at all keeps the
tagged element's own frame unchanged — the same honest degrade `SvgElement::transform` always had,
never a guess.

This same, previously-unnoticed bug also meant [`SvgIndex`]'s own system-clustering
(`SvgIndex::assign_systems`, §3.3) was reading every grob's Y-coordinate as whatever the tagged
element's own (usually identity) frame reported — effectively always the same value — rather than
its real vertical position, for exactly the same reason. Fixed for free by the same change, since
`assign_systems` reads `SvgElement::transform` directly.

### 6.2 Some grob types are *never* individually tagged at all — they have no stencil of their own

A distinct, further finding, caught live while visually verifying §6.1's fix against a real
running app: `NoteColumn` — the typical X/Y-parent for a `NoteHead`, per §9.2's object-tag
mechanism — never appears as a `data-grob-type="NoteColumn"` element in real SVG output at all,
confirmed by grepping a real instrumented build's own SVG for every `data-grob-type` value it
actually contains. `NoteColumn` is a purely layout/alignment grob with nothing to draw; LilyPond's
`output-attributes` mechanism only ever tags a grob whose stencil is actually printed, so a grob
with no stencil is simply absent from the tagged-element set, not present-but-untransformed like
§6.1's finding. `crate::svg::index::SvgIndex::grob` therefore honestly returns `None` for such a
grob's id, and `GrobTree::apply_svg_positions` (§4.2) leaves its `absolute_position` at `None` —
there is no principled way to give it a real position from the rendered output, since it drew
nothing to read one from. `crate::query::spatial::SpatialIndex::build` and
`crate::overlay::scene::build_primitives` were both updated to treat this the same way as a grob
absent from the SVG output for any other reason: excluded from the spatial index (a fabricated
`(0, 0)` box would make it hit-testable/cullable at a specific, wrong place), and any
`ParentRelationLine` that would have pointed at it silently omitted rather than drawn to `(0, 0)` —
confirmed directly against the real running app: every note's parent line previously converged on
the same wrong point at the page corner, which a fabricated position for `NoteColumn` alone would
not have fixed, since the grob genuinely has nothing to report.

### 6.3 Slur hover bounds come from the rendered curves

On LilyPond 2.26.0, both continuous slurs and the individual pieces of broken slurs were
observed with unresolved `X-extent` and `Y-extent` at the probe hook. The previous model
converted these missing extents to zero, so the spatial index could only match a small region
around the slur's reference point, not the visible curve.

`svg::slur_bounds` now measures `Slur` and `PhrasingSlur` paths in the rendered SVG: cubic
extrema after composing transforms, union of sibling paths, and stroke padding. The supported
path vocabulary is `M/L/C/Z`, absolute or relative, as emitted for LilyPond's solid and dashed
slurs. Unsupported or malformed geometry yields no replacement bounds. Other grob types retain
their existing geometry. No probe callback or layout evaluation changes.

`GrobTree::apply_svg_positions` converts the resulting absolute, Y-down bounds to relative,
Y-up extents around the existing reference point. Spatial hit-testing and overlays therefore
consume the same recovered box. `tests/slur_hover.rs` compiles real continuous, broken, and
dashed phrasing slurs and checks the first hover hit at a point evaluated independently on each
rendered curve; unit tests cover extrema, transforms, stroke padding, and unsupported paths.
Hit-testing remains bounding-box based, not a distance-to-curve test.

## 7. Measured overhead

`crates/groblens/tests/invariant.rs`'s own corpus-wide run (96 compilable fixtures, most of them
`fixtures/minimal`/`syntax`/`markup`/`lyrics`/`structure`-scale, both an uninstrumented and an
instrumented `-dbackend=ps` compile of each) completed in **78.4 s** on this machine (Apple
Silicon, macOS, LilyPond 2.26.0) — an average of roughly 0.4 s per compile across both sides
together, with no fixture in this set large enough to isolate instrumentation overhead from
process-spawn and LilyPond-startup cost, which dominate at this scale.

**A dedicated, budgeted overhead figure over the corpus's `large/`-scale fixtures — wall-clock and
peak memory, instrumented vs. uninstrumented, on both supported versions — was not completed in
this pass.** Recorded here as an honest gap per this module's own testing requirement, rather than
a fabricated number. Follow-up: add such a measurement, ideally as a `criterion` benchmark
alongside `crates/groblens/benches/`, comparing a `large/` fixture's instrumented and
uninstrumented build time directly.

## 8. What remains open

- ~~**Wiring `X-offset`/`Y-offset`'s already-measured-safe non-forcing read**~~ **Closed a
  different way** (§4.2, §6.1) — `GrobTree::apply_svg_positions` correlates the real position in
  from the SVG output directly; the raw-slot plumbing this bullet used to describe was never
  wired, and is no longer the recommended path (§4.2 explains why).
- **A genuinely non-forcing read for the full property snapshot** (§4.3), or ADR-0006's tier-2
  two-pass build architecture, whichever proves cheaper — extent's own §4.1 gap is closed; the
  property snapshot's is not, and `GrobRecord::properties` remains always empty.
- **Multi-`\score` disambiguation** (§2.2) — a per-`\score`-block ordinal in `context_path`'s
  `Score` segment, if a future consumer needs to distinguish movements within one manifest.
- **A real measured overhead figure** (§7) — now also covering §4.1's added extent-resolution work
  per grob, not only the pre-existing collection points it measured at the time.
- **A 2.24.4 re-verification of §9's byte-identical invariant, the `staff-space-points`
  lookup, and §4.1's own extent-read finding** — all measured only on 2.26.0 in this and the prior
  pass, no 2.24.4 installation having been available on the machine that made either change; see
  `crates/groblens/probe/PROVENANCE.md`. `crates/groblens/probe/lilyforge-2.24.ly` carries the
  identical Scheme change by direct propagation (the same method §9 itself already used) but has
  not been independently regenerated or corpus-tested against a real 2.24.4 binary.

## 9. `groblens`: staff size, and dual X/Y parentage — measured directly

### 9.1 The header cannot be written eagerly, once it carries the staff size

`groblens` asks for the manifest header to carry the build's
effective staff size, read from `ManifestHeader`, never assumed. The accessor, found by reading
`scm/lily/paper.scm`'s `layout-set-absolute-staff-size-in-module` and confirmed against real
output: `(/ (ly:output-def-lookup layout 'staff-space) (ly:output-def-lookup layout 'pt))`, where
`layout` is `(ly:grob-layout grob)` — verified to report `5.0` at the default global staff size,
`4.0` after `#(set-global-staff-size 16)`, and `3.0` after `#(set-global-staff-size 12)`, all on
LilyPond 2.26.0, confirming the analysis's independently measured
5pt-at-default finding and its generalisation to a non-default size.

**But the header cannot be written at probe-file load time**, which is where format-version 1's
header was written and where it would be natural to keep it. `-dinclude-settings` content runs
before the main file's own top-level forms — including any `\paper { #(set-global-staff-size N)
}}` the *score itself* contains. Measured directly: a settings file that captures staff-space
eagerly, loaded via `-dinclude-settings` ahead of a main file that calls
`#(set-global-staff-size 12)`, reports the *default* `5.0` — silently wrong for every score that
sets a non-default staff size. The fix, also measured: defer the header write to the *first grob
probed* (`lilyforge-write-header-if-needed!`, guarded by a flag) rather than to file load — by
then every `\paper`-block setting in the whole file has already taken effect, confirmed directly:
the same settings-file-plus-custom-size fixture, with the write deferred this way, correctly
reports `3.0`. The header remains the manifest's structurally first line either way, satisfying
`ManifestReader::new`'s "header is line one" contract unchanged.

### 9.2 Dual X/Y parentage: the first design measured 35x too slow, not merely "slower"

`docs/GLOSSARY.md`'s `reference point` entry requires `groblens` to model a grob's X-parent and
Y-parent as two separate identities. The first design tried: for `(ly:grob-parent grob axis)`,
compute a full partial `GrobId` — type, context path, moment, piece — by reusing this probe's own
`lilyforge-context-table` lookup, `lilyforge-find-moment`, and `lilyforge-piece-index` on the
*parent* object instead of `grob`. Confirmed safe in isolation (byte-identical PostScript output
on a small fixture), so the question moved to performance, per this module's own precision
discipline.

**Measured directly, `fixtures/generated/multi-movement.ly`** (the same "large" fixture §4.4's
`VoltaBracketSpanner` exclusion was itself found against): with only seven grob types
instrumented, this design cost **31.5s** against a **0.97s** uninstrumented baseline — over 30x.
Memoizing the per-grob identity computation (cache by grob-object identity, so a shared ancestor
is computed once rather than once per child referencing it) improved this to **16.8s** — still
over 17x, with only seven of the real probe's 164 instrumented types. The full 164-type probe
built with the un-memoized version did not complete within `crates/groblens/tests/invariant.rs`'s
own 60-second per-build timeout at all — the test failed with "one or both builds did not
complete," not a mismatch.

**Root cause, isolated by disabling each ingredient in turn**: `lilyforge-find-moment`'s
recursive, uncached walk up the X-parent chain — already present in the format-version-1 probe,
called once per grob for its *own* moment — was now being called two to three times more per
grob (once each for the X-parent's and Y-parent's moment), and, critically, **redone from scratch
for every child that shares an ancestor**: every note in one `NoteColumn`, every column in one
system, each triggering an independent walk of the same chain. `after-line-breaking` was also
confirmed **not** to fire in parent-before-child order (a real instrumented compile logging call
order found a `NoteHead`'s own callback firing *before* its `NoteColumn` parent's — the single
most common parent relationship in any score), which independently rules out a "cache of
already-finalised ids, populated as each grob's own callback fires" — the parent's own callback
frequently has not happened yet when the child asks.

**The design that replaced it**: assign every grob touched by this probe a small, opaque,
per-build integer — never a `GrobId`, purely an `eq?`-keyed object tag — the first time anything
asks for one (`lilyforge-obj-id!`), memoized in a hash table keyed by grob-object identity.
Reading a parent's tag costs one `ly:grob-parent` call plus one hash lookup: no recursion, no
context-path recomputation, and the *number of children sharing a parent* no longer affects cost
per lookup. Measured directly, same fixture, full 164-type probe: **19.6s** — against the
*already-shipped* format-version 1 probe's own **21–27s** on the same fixture
(run-to-run variance observed on this machine; both figures are the same order of magnitude).
This addition's marginal cost is noise relative to the overhead the committed probe already
carried before this work. The full corpus invariant suite (`cargo test -p groblens --test
invariant`), including this large fixture, passed byte-identical with this design, in 103.6s
total wall time for the whole corpus.

`groblens::model::GrobTree::from_manifest` resolves an object tag to a real `GrobId` by building a
`tag → GrobId` map from every record's own `(obj_id, id)` pair and looking a parent tag up in it —
**exact**, never ambiguous (two different real grobs never share a tag, unlike the abandoned
partial-key design, which could have had more than one candidate share every field but `ordinal`).
A tag with no entry (the parent's grob type is in `NEVER_INSTRUMENT`, §4.4, and so was never
probed) resolves to `None` — the "missing parent reference degrades honestly" applied exactly.

**Later correction: the tables were not keyed by identity.** The design above calls for identity,
but the probe read and wrote its grob-keyed tables with `hash-ref`/`hash-set!`, which hash and
compare by `equal?`. Grobs are not spread over buckets that way, so every lookup scanned the others
and the cost grew with the square of the grob count; the context-path and system tables had the
same fault. All three now use `hashq-ref`/`hashq-set!`. Measured against LilyPond 2.26.0 on a score
of 12,300 grobs: 87s before, 15s after, 13s uninstrumented, with an identical manifest (header
aside) and identical SVG. The ordinal table keeps `equal?`, since its keys are lists. The timings
earlier in this section predate the correction.

## 10. The trace extension, and which reads it can actually make

`grobtrace` (`docs/GROBTRACE.md` is its own reference; this section records only the probe-side
measurements that decided its shape) needed a second question answered empirically before writing
a line of collection code: *which additional runtime facts, beyond what the manifest already
carries, can this probe read without perturbing output?* §4's tier-1 narrowings already answered
"not extents, not offsets, not a blind property snapshot" for `ly:grob-property`. The trace
extension needed to know whether that verdict was final, or an artifact of *how* those reads were
made.

### 10.1 `ly:grob-property-data` is a different call, not a redundant one

`ly:grob-property` resolves a property's stored value, calling it if it is a procedure or an
`ly:unpure-pure-container?` and caching the result — that resolution is exactly what §4 measured
as unsafe. `ly:grob-property-data` returns the *raw* stored value with no such resolution. Measured
directly, isolating the difference: reading `'stencil` via `ly:grob-property` at
`after-line-breaking` on a fixture covering overrides, a slur, dynamics and a broken spanner
perturbed real PostScript output (`char 316451` on the first fixture this was tried against, a
byte-for-byte divergence starting mid-glyph-stream) — the same class of finding §4 already made.
The identical fixture, reading the identical property via `ly:grob-property-data` instead,
produced byte-identical output. So did reading `'color`, `'X-offset` and `'X-extent` the same way,
across the fixture and, later, the full corpus (§10.3). `ly:grob-property-data`'s raw value can
then be inspected — `procedure?`, `ly:unpure-pure-container?` — without ever calling it: a property
already holding a plain value (never went through a callback, or the engine itself already forced
and memoised it before this probe's own hook ran) is reported as that value; one still holding a
procedure or container is reported `unresolved`, never forced to find out. This is the entirety of
`PropertyObserved`'s collection method — the module comment above `lilyforge-engraver-name` in
`gen_probe_core.scm` records the same finding at the point it is used.

### 10.2 `GrobCreated` and `EngraverAssigned` cost nothing new

The acknowledger (`Lilyforge_stamp_engraver`, §2) already runs, unperturbing, for every grob at
creation time, and already reads `(ly:grob-property grob 'meta)` for its `name` field — the same
read `lilyforge-probe` itself performs later, just at an earlier point in the pipeline. Adding a
second read of the same property at the same already-safe call site, and writing an additional
record to a second, independent port, measured byte-identical immediately, on the first attempt.
The one genuine gap: `source-engraver`'s own class is always `<Translator>` under GOOPS
introspection (`class-of`/`class-name` do not distinguish `Note_heads_engraver` from
`Stem_engraver` — LilyPond's translators are not GOOPS-subclassed per type) and no
`ly:translator-name`-shaped accessor takes a live translator *instance* (`ly:translator-name`
itself is for a translator *definition*, from `(ly:get-all-translators)`, and raises
`Wrong type argument ... (expecting translator definition)` on an instance — confirmed directly).
The engraver's own name is, however, always present in its `write`/`format` representation —
`"#<Translator Note_heads_engraver >"` — confirmed for every engraver acknowledged across the test
fixture; `lilyforge-engraver-name` extracts it with a plain substring scan between the fixed
`"#<Translator "` prefix and the following space, never a property read of any kind.

### 10.3 Corpus result and limit enforcement

The full fixture corpus (106 non-error, non-project `.ly` fixtures), built once uninstrumented and
once with the trace-extended probe attached and a filter requesting every event kind on a broad
grob-type/property selection, `cmp`-compared byte-for-byte: **100 matched, 0 genuine mismatches,
4 skipped** (a build that did not complete on either side — none did, for reasons unrelated to
tracing), and 2 apparent mismatches on `fixtures/minimal/empty-music.ly` and
`fixtures/minimal/version-only.ly` that are not real: neither fixture produces a `.ps` file at all
on *either* side (an empty score has no printable output), the same documented edge case
`crates/groblens/tests/invariant.rs`'s own module comment already names — a quick comparison
script that does not special-case "both sides produced nothing" reports this as a mismatch where
the real, authoritative test (which does) reports neither a pass nor a fail, correctly, by simply
not counting the fixture. The authoritative gate itself —
`cargo test -p groblens --test invariant` — passed, unmodified, against the regenerated probe.
`TraceLimits::max_events` enforcement was verified separately: a filter capping collection at 5
events produced exactly 5 `trace-event` records followed by one terminal `(trace-dropped (reason
. "max-events") ...)` record, with PostScript output still byte-identical to an uninstrumented
build — closing collection early never touches anything layout-relevant, only the trace port.

### 10.4 What remains open

- **2.24.4 verification specifically** — §9's own gap widens: the trace extension was added to
  `gen_probe_core.scm` and regenerated for real only against 2.26.0 (no 2.24.4 installation was
  available on the machine that made this change); `crates/groblens/probe/lilyforge-2.24.ly`
  carries the identical, version-independent core by direct propagation, the same method §9.1
  already used and the same outstanding regeneration this leaves for whoever next has a 2.24.4
  installation to hand.
- **`CallbackEntered`/`CallbackReturned` remain unsupported in this probe generation.** A
  non-forcing *peek* (§10.1) can report a value already resolved by the engine, but cannot observe
  the moment a still-unresolved callback is invoked without either forcing it (proven unsafe, §4
  and §10.1) or replacing the stored procedure with a wrapper before interpretation — a
  fundamentally different technique from every other collection point in this probe, requiring its
  own empirical safety case this pass did not have the budget to build and verify to the same
  standard as the rest of the file. `docs/GROBTRACE.md` records this as a typed, honest
  `Unsupported` capability rather than a simulated event.
