# `grobtrace`: trace format, empirical hook matrix, and evidence discipline

This document is `grobtrace`'s counterpart to `docs/GROBLENS-PROBE.md`: the empirical basis for
every non-obvious decision in the trace extension and the runtime/static join, recorded so a later
change (or a later LilyPond release) can extend this crate without re-deriving what is already
known. `docs/GROBLENS-PROBE.md` §10 records the probe-side measurements that decided the trace
extension's shape; this document covers the Rust-side format, the correlation/provenance join, and
the Override Generator built on top of it.

---

## 1. The trace artifact

A second, independent file next to the grob manifest — never a second manifest, never a shared
port. `xtask/src/command/gen_probe_core.scm`'s trace-extension section (documented above
`lilyforge-engraver-name` in that file) writes it, gated by two environment variables
(`LILYFORGE_TRACE_FILTER_PATH`, `LILYFORGE_TRACE_PATH`) an ordinary `groblens`-only instrumented
build never sets. `crates/grobtrace/src/trace/parse.rs` reads it back with the same
truncation-resilient, forward-compatible discipline `groblens::manifest::parse` already
established: one `write`-emitted s-expression per line, an unrecognised alist key or record kind
skipped rather than failing the whole read, a stream ending mid-record yielding every complete
record before it plus one final `Truncated` signal.

### 1.1 Wire shape

```scheme
(trace-header (format-version . 1) (probe-version . "1") (lilypond-version . "2.26.0")
              (generated-at . "2026-08-09T12:11:00Z") (filter <echoed-filter-datum>))
(trace-event (seq . 0) (kind . grob-created) (grob-type . "NoteHead"))
(trace-event (seq . 1) (kind . engraver-assigned) (grob-type . "NoteHead")
             (engraver . "Note_heads_engraver"))
(trace-event (seq . 74) (kind . property-observed) (grob-type . "NoteHead")
             (context "Voice" "Staff" "Score") (moment (0 . 1) (0 . 1)) (ordinal . 0)
             (piece . #f) (property . "color") (value . unrepresentable))
(trace-dropped (reason . "max-events") (at-sequence . 5))
```

`format-version` is the trace stream's own counter, independent of the manifest's `format-version`
and of `probe-version` (`lilyforge-trace-probe-version` in the generated core, currently `"1"`) —
the trace is a second artifact rather than a change to the manifest's own record shape, so the two
version counters never need to move together.

**The double-tagged filter echo.** The header's `filter` field is `(cons 'filter
lilyforge-trace-filter)`, and `lilyforge-trace-filter` is itself the whole `(filter ...)` datum
read from the filter file — printing as `(filter filter (grob-types ...) ...)`. This is not a bug;
`trace::parse::decode_filter` and `Sexpr::assoc` are both written to tolerate a stray leading tag
symbol in an alist (skip it, keep scanning), covered directly by
`trace::collect::tests::decoder_tolerates_the_probes_double_tagged_echo`.

### 1.2 Event identity

`GrobCreated`/`EngraverAssigned` events come from `Lilyforge_stamp_engraver`'s acknowledger — the
same already-safe hook the manifest's own context-path stamping uses — and so run *before* the
grob's identity (context path, moment, ordinal, piece) is fully computed. They carry only a grob
type, never a full `GrobId`. `PropertyObserved` events come from `lilyforge-probe` itself, the
manifest's own collection point, and so always carry the complete identity a manifest record for
the same grob has (context path, moment, ordinal, piece) — joinable to it by identity alone, no
separate correlation step. This asymmetry is real, not an oversight: computing a `GrobCreated`
event's own identity would mean either duplicating `lilyforge-probe`'s moment/ordinal computation
at acknowledge time (a second, redundant walk, and a source of eventual drift between the two) or
deferring the write, which defeats the point of an acknowledge-time hook.

**What a consumer may therefore conclude from one of these events.** A type-only match is the only
match available, and for a while `provenance::chain` attached one contribution *per matching
event* — which meant every `NoteHead` creation in the build appeared in every `NoteHead`'s
provenance chain, dozens of identical rows each claiming to corroborate one specific grob. A
type-level fact stated once is honest; the same fact restated per event, inside a view about one
grob, is not. `provenance::chain::trace_contributions` now collapses them to one contribution per
distinct fact (one `GrobCreated`, one `EngraverAssigned` per engraver name), whose reason states
the scope explicitly — "about every NoteHead in this build (14 events), not this one" — and cites
the first event's sequence as evidence. `PropertyObserved` keeps its per-event contribution, since
it genuinely identifies one grob; it is additionally filtered by the property it names, so an
observation of a different property is not offered as evidence about this one.

### 1.3 `\once` eligibility is not a containment test against the site's own span

A `\once \override` site's `lilyparse::semantic::OverrideSite::scope` is the span of the
`\once \override …` statement itself. The note it affects begins *after* that span ends, so
asking "does this site's scope contain the grob's own source span?" — which is how
`provenance::chain` decided `\once` eligibility — answers **no for every grob there has ever
been**, and no `\once` was ever attributed to anything. Measured directly, on a two-staff fixture
with `\once \override NoteHead.color = #red` in front of a note LilyPond really did colour red:
the chain reported the site `out-of-scope`, "attached to a different music event than the one that
created this grob".

A `\tweak` needs no equivalent and is why the bug survived: LilyPond gives the music event a
`\tweak` decorates an origin *inside* the `\tweak`'s own source text, so the grob's textedit span
does land within `scope` there, and the same test answers correctly. The two forms look
interchangeable in the code and are not.

`OverrideSite::applies_to` (`lilyparse`) carries the fix: for a `\once` site, the span of the
first following sibling in the same music expression that is not itself another override-shaped
statement — the music the `\once` actually takes effect on. Consecutive modifiers are skipped, so
`\once \override A \once \override B c4` has both sites applying to `c4`; a `\once` with
nothing following it reports `None` and is dispositioned `out-of-scope` with that as its reason,
rather than being attributed to unrelated music further out. A following `{ … }` group is
descended through to its first element, since that is the moment the `\once` reaches — reporting
the whole group would claim it reached every note inside.

**The one case this is an upper bound rather than an answer.** A `\once` in front of a
simultaneous `<< … >>`, a `\repeat`, a `\tuplet` or a `\new` body keeps the whole expression's
span: "the first moment" there is not a single syntactic element (every voice of a `<< … >>` has
its own first event), and picking one would be a guess. Every grob whose origin falls inside such
an expression is therefore reported `applied` for that `\once`, which over-reports when the
expression spans more than one moment. It is a strictly narrower claim than the alternative of not
attributing the `\once` at all, and deciding it exactly needs moment data this static analysis
does not have. `provenance::chain` tests containment
against `applies_to` for `Once` and against `scope` for `Tweak`, and says in situ why the two
differ.

---

## 2. Empirical hook matrix

Measured directly against LilyPond 2.26.0 (§4 below records the corpus run); **2.24.4 was not
available** on the machine that made this change — `crates/groblens/probe/PROVENANCE.md`'s
`lilyforge-2.24.ly` entry records the same direct-propagation method §9 of `docs/GROBLENS-PROBE.md`
already used for the parent-identity core, applied again here, with the same outstanding gap.

| Event kind | Supported | Collection point | Basis |
|---|---|---|---|
| `GrobCreated` | Yes | `Lilyforge_stamp_engraver` acknowledger | Reuses an already-safe hook; adds no new read. |
| `EngraverAssigned` | Yes | Same acknowledger | `source-engraver`'s own class name, read via its printed form (`"#<Translator Note_heads_engraver >"`), never a property read. |
| `PropertyObserved` | Yes, non-forcing only | `lilyforge-probe` (`after-line-breaking`) | `ly:grob-property-data`, never `ly:grob-property` — see §3. |
| `CallbackEntered` | **No** | — | See §5. |
| `CallbackReturned` | **No** | — | See §5. |

The `TraceEventKind` enum keeps `CallbackEntered`/`CallbackReturned` as variants — the API is
normative in capability, not merely in what this generation constructs — but no code path in this
crate ever builds one. A filter that names `callback-entered`/`callback-returned` in `event_kinds`
collects nothing for those kinds; nothing in this crate currently surfaces that as a distinct
`TraceCompleteness::Unsupported` at the Rust layer (the Scheme side simply never matches the kind) —
a caller that specifically needs to know the capability is absent, rather than merely quiet, should
check for zero `CallbackEntered`/`CallbackReturned` events and consult this table; there is no
explicit typed signal for it yet.

---

## 3. Why `ly:grob-property-data`, not `ly:grob-property`

`docs/GROBLENS-PROBE.md` §4 already proved that reading extents, offsets, or a blind property
snapshot via `ly:grob-property` at `after-line-breaking` perturbs real PostScript output — forcing
a callback-valued property changes *when* it is computed, and downstream layout can depend on
that timing. The trace extension needed to know whether that verdict covered every read, or only
the specific ones already tried.

**Measured directly** (a controlled fixture with a plain `\override NoteHead.color = #red`
alongside a callback-backed `Stem.X-offset` and `NoteHead.stencil`):

- `ly:grob-property grob 'stencil` — **perturbs** output (`cmp` diverges at a specific byte
  offset, isolated to this one call).
- `ly:grob-property-data grob 'stencil` — raw slot inspection, **no forcing**, **byte-identical**.
  The raw value was already a resolved `#<Stencil>` object in this case (the engine itself had
  already forced and memoised it before this probe's own hook ran) — `ly:grob-property-data`
  simply reports what is already there, never triggers the computation.
- `ly:grob-property-data grob 'X-offset'` on the same fixture returned the **unresolved**
  procedure `#<procedure ly:note-head::stem-x-shift (_)>` — genuinely not yet computed, correctly
  reported `ObservationPhase::Unresolved` rather than forced to find a value.

`PropertyObserved`'s collection method, in full: peek the raw slot via `ly:grob-property-data`;
if it is a plain value (`procedure?`/`ly:unpure-pure-container?` both false), report it; otherwise
report `unresolved`. This is the entirety of the method — there is no fallback that forces
anything. It is an honest snapshot of what the engine has already decided by the time this probe's
hook runs, never a claim about read order (`ObservationPhase`'s own documentation states this).

---

## 4. Corpus validation

`crates/groblens/tests/invariant.rs` (the existing, authoritative gate) passed unmodified against
the regenerated probe — every ordinary instrumented build (no trace filter env vars set) produces
byte-identical output to one without the trace extension, because the entire extension is gated
behind `LILYFORGE_TRACE_FILTER_PATH`/`LILYFORGE_TRACE_PATH` and does nothing at all when neither is
set.

With a broad filter *enabled* (every event kind, several grob types, several properties), a
106-fixture sweep of the non-`errors`/non-`projects` corpus (`fixtures/generated`,
`fixtures/overrides`, `fixtures/scheme`, `fixtures/lyrics`, `fixtures/collisions`,
`fixtures/markup`, `fixtures/structure`, `fixtures/syntax`, `fixtures/unicode`,
`fixtures/minimal`, `fixtures/encoding`) `cmp`-compared instrumented-with-trace against
uninstrumented PostScript output: **100 matched, 0 genuine mismatches, 4 skipped** (both sides
failed to complete, for reasons unrelated to tracing), and 2 apparent mismatches
(`fixtures/minimal/empty-music.ly`, `fixtures/minimal/version-only.ly`) that are not real — neither
fixture produces a `.ps` file at all on *either* side (an empty score has no printable output),
exactly the documented edge case `crates/groblens/tests/invariant.rs`'s own module comment already
names; a crude comparison script that does not special-case "both sides produced nothing" reports
this as a mismatch where the real, authoritative test correctly does not.

`TraceLimits::max_events` enforcement was verified separately: a filter capping collection at 5
events produced exactly 5 `trace-event` records followed by one terminal `(trace-dropped (reason
. "max-events") ...)` record, with PostScript output still byte-identical — closing collection
early only touches the trace port, never anything layout-relevant.

A real, full end-to-end round trip (`crates/grobtrace/tests/collect.rs`,
`a_filtered_trace_collects_only_the_requested_grob_types`) — `trace::collect::prepare` through a
real `lilybuild::Builder::run`, then `trace::TraceReader` over the artifact — passes against the
installed LilyPond 2.26.0 and is part of this crate's own gated test suite.

---

## 5. What remains unsupported, and why

**`CallbackEntered`/`CallbackReturned`.** A non-forcing peek (§3) can report a value the engine has
already resolved, but cannot observe the moment a still-unresolved callback is *invoked* without
either forcing it (proven unsafe, §3 and `docs/GROBLENS-PROBE.md` §4) or replacing the stored
procedure with a logging wrapper before interpretation begins. The second approach is a
fundamentally different technique from every other collection point in this probe — it changes
*which* procedure LilyPond calls, not merely when the probe looks at what is already there — and
building its own empirical safety case (does substituting the procedure identity change anything
downstream that compares callbacks by `eq?`, does it interact correctly with
`ly:make-unpure-pure-container`'s dual pure/unpure calling convention, does it hold across every
instrumented grob type) has not been done. It is left as follow-up work, in the same spirit
`docs/GROBLENS-PROBE.md` §8 leaves several open items, rather than shipped as an unverified guess.

**`\set` causal linkage.** A `\set` context-property site enters a grob-property chain only when an
observed engraver/callback dependency links that context property to the selected grob property —
and this crate has no such dependency data (it would need `BuiltinDb`'s translator
`properties-read`/`properties-written` metadata cross-referenced against which callback actually
ran, itself blocked on the callback-observation gap above) and so every `\set` candidate is reported
`ObservedButNonCausal` unconditionally. This is the documented fallback for "otherwise", not a
shortcut around it — `provenance::chain`'s own `classify_once_or_event_scoped` states the reason
directly in the contribution's own `reason` field.

**Cross-file `\include` ordering.** `provenance::correlate::SourceSite::file_order` is supplied by
the caller (typically `lilyparse::db::Snapshot::compilation_unit_closure`, itself
include-aware and deterministic) rather than re-derived inside `grobtrace` — `OverrideSite` itself
carries no `FileId`. A caller that does not supply a real closure order and instead tags every
site `file_order: 0` (as this crate's own single-file tests and today's CLI wiring do) gets
correct ordering *within* one file and an undefined order *across* files — acceptable for the
single-file scope `apps/lilyforge-cli`'s `grob why|override` currently target, and recorded here
rather than left implicit.

**Persistent statements at an object's source point.** With a grob source map, the compatible
stack excludes `\override` and `\revert` statements after that object's attachment in the same
file. They remain visible as `OutOfScope` evidence. A later revert therefore cannot erase an
earlier slur's override, and a later override cannot retrospectively supersede it. Without an
attachment the existing whole-file replay remains; cross-file order still comes from the caller.
This is static source ordering, not a general execution trace of reordered or repeated variables.

**`\once`/`\tweak` moment precision.** Without a moment-indexed source map (only a grob-indexed
one, `groblens::sourcemap::GrobSourceMap`, exists), confirming that a `\once`/`\tweak` site's own
scope actually covers the *runtime* grob's attachment point relies on the target grob's own
resolved span containment inside the site's `scope: TextRange` — real when a `GrobSourceMap` is
available (built from a build's own SVG output, `apps/lilyforge-cli`'s `grob why|override` locate
one by the `{manifest-stem}.svg` sibling-file convention on a best-effort basis) and `Unresolved`
honestly when it is not, never a guess either way.

**Where a proposal is written.** Every form `override_gen::propose` produces is inserted at the
target grob's own music event, so the edit belongs in the file holding that event — for a note in
an `\include`d file, not the entry. `propose` refuses (`OverrideError::AnchorInAnotherFile`) when
the anchor is in another file than the text it was given, and `verify` takes that file's path and
patches it in an overlay that keeps the unit's directory layout.

**Verification's post-edit re-derivation.** `override_gen::verify` confirms a proposal's
temporary-overlay rebuild *succeeded or failed* as a real, `lilybuild`-backed signal, but does not
itself re-run `provenance::provenance` against the rebuilt artifact to confirm the target property
actually reached its desired value — `VerificationState::Inconclusive` is the honest state a
passed rebuild returns until that re-derivation is wired in (deliberately left to a caller that
already holds the toolchain/probe-registry machinery `grobtrace` itself does not depend on, per
its own charter). `apps/lilyforge-cli grob override --verify` does not yet drive this end to end;
`docs/CLI.md` §4.11 records the same gap in the CLI's own terms.

---

## 6. Spacing and break collection — no probe change

The trace format is not extended for paper-column spacing/break facts, because it does not need to
be: `PaperColumn` and `NonMusicalPaperColumn` are ordinary grobs, already reached by the existing
`after-line-breaking` collection point (verified directly against
`crates/groblens/generated/default-properties-2.26.txt` and
`crates/groblens/probe/lilyforge-2.26.ly:328,693`), and `line-break-permission`,
`line-break-penalty`, `page-break-permission`, `page-break-penalty` are ordinary grob properties on
`NonMusicalPaperColumn` — `docs/GLOSSARY.md`'s `non-musical column` entry already names them.
`grobtrace::spacing::collect::break_property_filter` (a new function, not a probe change) simply
configures the *existing* `TraceFilter::observing` mechanism §1–§3 above already describe. Nothing
in `xtask/src/command/gen_probe_core.scm` changed for it, and the byte-identical-layout gate
(`crates/groblens/tests/invariant.rs`) is therefore untouched by construction.

### 6.1 What is real today

| Fact | Source | Real? |
|---|---|---|
| Column identity, moment order | `groblens::manifest::GrobId` (manifest) | Yes |
| Column `system` (line-break scope only) | `groblens::manifest::GrobRecord::system` — a real, populated global ordinal | Yes |
| `line-break-permission`/`line-break-penalty`/`page-break-permission`/`page-break-penalty` | `TraceEventKind::PropertyObserved` via `break_property_filter` | Yes, when `--trace` is collected with that filter |
| Line-break `selected` | Derived from a `system` transition between consecutive non-musical columns | Yes |
| Column extent (`grobtrace::spacing::horizontal`'s "actual distance", extent half) | `groblens::model::GrobTree::extent_x` | **Real for many column-bearing grob types** — a separate `groblens`-crate follow-up (§6.2 below) wired a non-forcing extent read after this section was first written; `docs/GROBLENS-PROBE.md` §4.1 has the measurement |
| Column absolute position (the other half of "actual distance") | `groblens::model::GrobNode::absolute_position`, correlated by `groblens::model::GrobTree::apply_svg_positions` from this build's own rendered SVG output | **Real, when the caller correlates SVG** (a grob-tools follow-up — `docs/GROBLENS-PROBE.md` §4.2/§6.1/§6.2). `crate::collision`'s `candidate::candidates_for_page` already requires this real value (never the old always-`(0, 0)` fallback — a caller with no correlated SVG simply gets no candidates, never a fabricated shared origin); `crate::spacing::horizontal` below still reads the older `GrobTree::absolute_position_staff_space` fallback and has not yet been moved onto the stricter check — a real, disclosed remaining follow-up |
| Page-break `selected` | Would need `groblens::manifest::GrobRecord::page` | **No — always `0` in every probe generation so far** |
| Spring/rod ideal/minimum distance | Internal to the spacing engine, not a grob property | **No observation point exists** |
| Page-breaking candidate/global cost components | Internal to the page-breaking algorithm, not a grob property | **No observation point exists** |

`grobtrace::spacing::horizontal::SpacingAnalysis` and `grobtrace::spacing::breaking::BreakAnalysis`
report every "No" row above as `AnalysisCompleteness::Unsupported`/`Partial`, never a fabricated
value — the same discipline `crate::collision` already applies to its own placeholder-extent gap: if
candidate costs are unavailable, state only the constraints and final selection, not an invented
optimisation rationale.

### 6.2 The extent gap, closed; the offset gap, the real remaining follow-up

This section originally recorded the extent/offset placeholder as future work: a genuinely new probe
collection point, reading `X-extent`/`Y-extent`/offset via the **non-forcing**
`ly:grob-property-data` accessor §3 above already proved safe for `PropertyObserved`, never tried
for extent/offset specifically. It has since been tried, as a separate `groblens`-crate follow-up
(the spacing work itself needed no probe change at all — §6's own opening claim, unaffected) —
`docs/GROBLENS-PROBE.md` §4.1 has the full empirical record: a controlled fixture, then the entire
fixture corpus via `crates/groblens/tests/invariant.rs`, both byte-identical.
`RawGeometry::x_extent`/`y_extent` are real today for many grob types, which is why the table above
now splits "column extent" (real) from "column absolute position" (still a placeholder) where it
used to list one combined, always-placeholder row.

**Absolute position/offset from the probe's own manifest field remains unwired** — measured safe by
the identical method (`docs/GROBLENS-PROBE.md` §4.2), but `RawGeometry::x_offset`/`y_offset` are
still a plain `f64` on the wire, not `Option<f64>`, and closing that gap needs a manifest field-type
change not yet made, for a property that resolves at `after-line-breaking` markedly less often than
extent does (§4.2's own measurement).

That said, a **separate** mechanism has since closed the practical absolute-position gap for at
least one caller, without touching the probe or the manifest at all:
`groblens::model::GrobTree::apply_svg_positions` correlates a grob's real absolute position straight
from this build's own rendered SVG output (`docs/GROBLENS-PROBE.md` §4.2/§6.1/§6.2). This is the
same real value the manifest offset field would eventually supply, reached by a different route.
`crate::collision`'s `candidate::candidates_for_page` was updated to require it — the
`fixtures/collisions/` corpus now produces real findings against real geometry, not just a real
extent shape composed against a shared, uninformative offset (`crates/grobtrace/tests/collision.rs`
verifies this against real LilyPond builds). `crate::spacing::horizontal` and `crate::diff` were
**not** updated in the same pass — they still read the older
`GrobTree::absolute_position_staff_space` fallback (always `(0, 0)` for an uncorrelated grob) — so
wiring either the manifest offset field or, more cheaply, SVG correlation into those two remains the
real, concrete follow-up this section originally recorded, now narrowed to two call sites instead of
three.

---

## 7. Performance

Measured with `cargo bench -p grobtrace --bench trace`, Apple M3 Max, Darwin 23.6.0 arm64, `rustc`
1.94.0, release profile. Criterion's own reported mean, one run:

| Operation | Target | Measured |
|---|---|---|
| Parse 100,000 trace events | < 250 ms | **~155 ms** |
| Build `CorrelationIndex` + query, 2,000-override synthetic fixture | < 200 ms | **~42 µs** |
| Targeted `provenance` query, indexes warm | < 10 ms | **~0.89 µs** |

`propose`'s own generation-excluding-verification target (< 25 ms) is not yet benchmarked separately
— `crates/grobtrace/benches/trace.rs` covers the three operations above; a `propose` bench needs a
`GrobSourceMap` fixture (built from real SVG output) the other three do not, and was left for the
same reason `docs/GROBLENS-PROBE.md` itself leaves some measurements as recorded follow-up rather
than fabricated. The targeted trace-collection overhead (< 15% wall time, < 20% peak memory, versus
`groblens`'s own baseline) likewise needs a real-build harness distinct from these pure-Rust
benchmarks; §4's corpus run establishes correctness, not overhead, and a dedicated overhead
measurement is the same kind of follow-up.

### 7.1 Analysis benchmarks

Measured with `cargo bench -p grobtrace --bench analysis`, same machine/toolchain as above, over
`crates/grobtrace/benches/analysis.rs`'s synthetic 4-page, 640-grob fixture (40 columns/page, 4
grobs/column) — **not** the 100-page target fixture, which has not been built; the numbers below are
real measurements of a smaller corpus, not a claim about the 100-page target.

| Operation | Corpus | Measured |
|---|---|---|
| Collision candidate generation + exact skyline penetration | 4 pages, 640 grobs | **~11.3 ms** |
| Explanation rule evaluation | findings from the same 640-grob run | **~2.4 µs** |
| Geometric diff (tiered matching + geometry), one page moved | two 4-page, 640-grob trees | **~2.97 ms** |

Scaling to the specification's exact 100-page/1,000-finding targets, and a gated real-process
harness for `grobtrace::scheme::eval` startup/timeout overhead and spacing-trace collection
overhead against a real LilyPond build, are left as the same kind of recorded follow-up as §7's own
`propose` gap above — `crates/grobtrace/tests/scheme.rs`'s real-LilyPond-gated tests already
exercise the Scheme evaluator's correctness and timeout enforcement end to end; they are not yet a
timed benchmark.

## 8. Related documents

- `docs/GROBLENS-PROBE.md` — the probe's own empirical record, including §10's trace-extension
  measurements this document builds on.
- `docs/adr/0006-scheme-probe.md` — the byte-identical-layout invariant every line of the trace
  extension is written against.
- `docs/EXPLANATIONS.md`, `docs/SCHEME-DEBUGGER.md` — the analysis layer's own normative documents,
  for the explanation rule catalogue and the Scheme evaluator's security framing respectively.
