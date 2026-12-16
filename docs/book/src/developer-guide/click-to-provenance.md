# Click → provenance → override, end to end

`docs/ARCHITECTURE.md` §5.3 names this walkthrough as "the journey the whole ecosystem exists to
make possible." This page is that walkthrough, traced through the actual types and files that carry
it, the same way [Point-and-click, end to end](point-and-click.md) traces the simpler click → source
jump. Read that page first if the coordinate/anchor/index machinery it documents is unfamiliar —
this page starts where it leaves off: a musician has already clicked something in the preview, and
now wants to know *why a grob looks the way it does*, and then *change it*.

---

## The four stages, and where each one's logic actually lives

```text
1. Hit-test          click coordinates -> ranked GrobIds        groblens (spatial index)
2. Inspect           a GrobId -> full detail + snapshot          groblens (manifest + BuiltinDb)
3. Provenance        one property -> a ProvenanceChain           grobtrace (runtime x static join)
4. Override          a desired value -> a verified TextEdits     grobtrace (override_gen)
```

Every stage crosses `lilybridge` as a DTO projection, never as computed geometry or computed
prose — `docs/adr/0004-logic-in-rust.md`'s discipline, restated for this feature specifically in
that ADR's own "no `\override` assembled from parts" line.

## 1. Hit-test: a click becomes ranked candidate grobs

```text
1. PreviewPage.tsx           onMeasuredViewBox callback + the click event's own offsetX/offsetY
   (click handler)           give a point in the same SVG user-unit space the preview already
                              renders in — a presentation-layer coordinate readout, not geometry.
2. grobActions.ts             dispatch grob/hit-test { build, page, point: PointDto, radius }.
   hitTestGrobs
3. handlers.rs                 handle_grob_hit_test -> GrobState::index_for(build) ->
   (lilybridge)                groblens::query::SpatialIndex::hit_test(point, radius) ->
                                Vec<GrobId>, ranked exactly as the R-tree index returns them ->
                                projected to Vec<GrobIdDto> (HitTestResultDto).
4. GrobInspectorPanel.tsx     the ranked list becomes the tree's initial selection candidates —
                              never re-sorted or re-filtered client-side.
```

`lilybridge` does not compute containment, distance or ranking; it calls
`groblens::query::SpatialIndex::hit_test` and projects the `Vec<GrobId>` it returns, in the same
order, into `Vec<GrobIdDto>`. See `crates/lilybridge/src/dto/grob.rs`'s `HitTestResultDto`.

## 2. Inspect: a `GrobId` becomes a full detail view

```text
1. grobActions.ts             dispatch grob/inspect { build, id: GrobIdDto }.
   inspectGrob
2. handlers.rs                 handle_grob_inspect -> GrobBuildIndex::tree (the parsed
   (lilybridge)                groblens::model::GrobTree for this build) -> GrobDetailDto::project()
3. GrobDetailDto::project()    assembles type, interfaces, causing engraver, system/page, the full
   (dto/grob.rs)                PropertySnapshotDto, and — the one field this domain is strictest
                                about — x_parent and y_parent as two independently optional
                                GrobIdDto fields, never one collapsed "parent". docs/GLOSSARY.md's
                                reference point entry calls that collapse "lying," verbatim, and
                                GrobDetailView.tsx renders two separately labelled, separately
                                navigable fields because of it.
4. GrobDetailView.tsx         renders the snapshot via PropertySnapshotTable (stage 3 below reuses
                                this exact component, not a second one).
```

## 3. Provenance: one property becomes an ordered, honest chain

This is the join `docs/ARCHITECTURE.md` §5.3 calls out by name — the one place `grobtrace` sits
above both `groblens` (runtime: the manifest, the trace) and `lilyparse` (static: every
`OverrideSite` in scope), because neither of those two crates knows about the other.

```text
1. PropertySnapshotTable.tsx  a row is expanded (never eager for the whole snapshot — this is why
   (on-demand expansion)      the <150ms performance target in the README is for one chain, not
                              every property at once).
2. traceActions.ts             dispatch trace/provenance { build, source, id: GrobIdDto,
   fetchProvenance             property: string }.
3. handlers.rs                  handle_trace_provenance -> resolve_grob_source (a throwaway
   (lilybridge)                 single-file lilyparse static analysis of the request's own
                                 --source-equivalent) -> grobtrace::provenance::build_chain
                                 (or the crate's real entry point — see grobtrace's own developer
                                 page once written) -> ProvenanceChainDto.
4. ProvenanceChainView.tsx    renders every ProvenanceContributionDto with its own
                                ContributionDispositionDto badge — all nine variants (Applied,
                                Superseded, Reverted, Expired, OutOfScope, WrongContext,
                                DifferentTarget, ObservedButNonCausal, Unresolved) get a distinct
                                label, never color alone. winner: None renders a visible
                                "unresolved" banner, never a bolded guess at which contribution
                                looks most likely. A WrongContext/OutOfScope contribution renders
                                its own reason string alongside the badge — the "why it didn't
                                win" context, not just "it didn't."
```

**Trace evidence, on demand.** `trace/provenance`'s cheap, default path (`with-trace: false`) never
requests `grobtrace`'s own instrumented trace collection, so every trace-dependent contribution's
completeness reports `Unavailable` by default — the honest state for a manifest-only chain.
`ProvenanceChainView.tsx` offers a **"Get trace evidence"** button whenever it sees exactly that
state: pressing it calls `fetchProvenance(..., { withTrace: true })`, which sends
`trace/provenance { with-trace: true, entry?, profile? }`. `handlers.rs`'s
`collect_trace_for_property` (`lilybridge`) then runs a *fresh instrumented rebuild*, filtered by
`grobtrace::trace::TraceFilter` down to exactly this grob's type/context and this one property —
narrow by design (`TraceFilter`'s own field doc: "narrow trace for one user query"), never a broad
collection that risks `TraceLimits::DEFAULT`'s safety bounds on a real score. The resulting trace
stream feeds `grobtrace::provenance::provenance` for real, and the chain re-renders with genuine
trace-backed contributions. This is a deliberate, disclosed design choice, not a stopgap: it is a
real rebuild (seconds), so it stays an explicit user action rather than the default fetch's
behaviour, which keeps the plain path's own <150ms budget intact. See the README's *Known
follow-ups* for the
full account.

## 4. Override: a desired value becomes a verified, insertable edit

```text
1. OverrideDialog.tsx         the user picks an EditIntentDto scope explicitly (SingleObject,
   (intent picker)             SingleMoment, ContextRemainder, ContextDefinition — never inferred
                                from the click; Range is the one variant not offered, since it
                                needs a moment-range picker that does not exist yet).
2. traceActions.ts             dispatch trace/propose { build, source, request: OverrideRequestDto }.
   proposeOverride
3. handlers.rs                  handle_trace_propose -> propose_from_request (shared with verify)
   (lilybridge)                 -> grobtrace::override_gen::propose -> OverrideProposalDto
                                 { form, edits: TextEditsDto, diff, rationale, file,
                                   verification, source_revision }.
4. DiffView.tsx               renders proposal.diff verbatim — colored only by each line's own
                                leading +/-/space/@@ character. Never a second diff recomputed
                                from edits; the design requires showing the diff as generated.
5. traceActions.ts             dispatch trace/verify { build, source, proposal (echoing
   verifyOverride              source_revision back) } -> handlers.rs's handle_trace_verify ->
                                propose_from_request's shared path -> grobtrace::override_gen::
                                verify -> VerificationStateDto.
6. VerificationStatus.tsx     renders all five states distinctly. Default "Apply" stays disabled
                                unless verificationAllowsDefaultApply(state) is true (Passed
                                alone); "Apply anyway (unverified)" is the only path past
                                Failed/Inconclusive/Unavailable/NotRun.
7. applyProposal.ts           applies proposal.edits — exclusively, never diff — through Monaco's
   (Apply button)              model.pushEditOperations, one atomic entry in that document's own
                                undo stack. No second undo mechanism exists or is needed.
```

**Real re-derivation, inside `grobtrace` itself.** `grobtrace::override_gen::verify` does not stop
at "the overlay recompiled" — a manifest re-read cannot confirm a property's value either way
(`groblens::manifest::GrobRecord::properties` is always empty in this probe generation), so
`verify` runs two further real, instrumented, trace-collecting rebuilds: the edited overlay again
(to read the target's actual post-edit value from its own `TraceEventKind::PropertyObserved`
stream) and the original, unedited source as a baseline (to confirm every `protected_non_targets`
grob was left alone). `Passed` is reported only when both hold; a `TraceCompleteness` short of
`Complete` on either rebuild degrades honestly to `Inconclusive`, never a guess. This lives inside
`grobtrace` itself, not in `lilybridge`'s handler — `handle_trace_verify` calls
`grobtrace::override_gen::verify` exactly as it always did, and gets the real result for free, as
does `apps/lilyforge-cli`'s own `--verify`. See `crates/grobtrace/CHANGELOG.md` for the full
account, including the one honest caveat: this fix's own end-to-end path could not be exercised
against a real `propose()` output in this development environment (the same pre-existing
`NoInsertionContext` gap `docs/BRIDGE-PROTOCOL.md` §8 already names blocks `propose()` itself
before `verify`'s new logic is ever reached) — its pure comparison logic is unit-tested instead.

## Why `lilybridge` rebuilds a `GrobSourceMap` per request, not once per build

Same reasoning as `PreviewState`'s own `SourceMap` (see
[Point-and-click, end to end](point-and-click.md#why-lilybridge-re-derives-its-own-sourcemap-rather-than-reusing-a-builds-cached-one)):
a `groblens::sourcemap::GrobSourceMap` names `FileId`s from a `Vfs` that must still be alive when
a `grob/source` or `trace/propose` request asks about it. `crates/lilybridge/src/grob.rs`'s
`GrobState` therefore holds no cached `Vfs` at all (unlike `PreviewState`) — its own module doc
explains this is deliberate, not an oversight: `GrobBuildIndex::index_for` rebuilds the source map
fresh, against the same `Vfs` as the request's own `ContextTree`, every time.

## Why hit-testing and geometry culling both stay server-side

`apps/lilyforge/eslint.config.js`'s no-frontend-geometry lint (scoped to `src/preview/**`,
`src/overlay/**`, `src/grob-inspector/**`, `src/grob/**`) mechanically enforces the same rule this
whole page describes: no distance computation, no containment test, no coordinate-space
conversion anywhere in those directories. `overlayStore.ts`'s viewport-scoped `geometry/scene`
request is culled by `groblens::overlay::OverlayScene`'s own server-side logic before the DTOs
ever reach the frontend — never a client-side filter of an already-fetched full scene.

## Testing this end to end

- `crates/lilybridge/src/handlers.rs::the_grob_domain_works_end_to_end_against_a_real_instrumented_build`
  — a genuine LilyPond 2.26 build, `run_instrumented_build`, then hit-test → inspect → query →
  source → geometry scene → provenance → propose → verify, all against real output. No synthetic
  fixture stands in for this one.
- `apps/lilyforge/src/grob/grobActions.test.ts`, `src/trace/traceActions.test.ts` — request-shape
  and response-handling correctness for every bridge action this page names.
- `apps/lilyforge/src/overlay/GeometryOverlayLayer.test.tsx` — alignment at 50/100/200% zoom.
- `apps/lilyforge/src/overlay/noGeometryLint.test.ts` — the lint proof itself, extended to the grob
  tools' directories.
- `apps/lilyforge/src/property-viewer/**/*.test.tsx` — every `ContributionDispositionDto`
  variant and every `ClassifiedDto` case rendered distinctly, queried by role/text.
- `apps/lilyforge/src/override-generator/**/*.test.ts(x)` — `applyProposal` calls
  `pushEditOperations` with exactly the edits provided, unmodified; `verificationAllowsDefaultApply`
  gates correctly on `Passed` alone; `resolveIntentForm` builds the right `EditIntentDto` for each
  picker state.
