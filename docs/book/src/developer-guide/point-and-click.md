# Point-and-click, end to end

`lilybuild::pointclick` does the hard part once, in Rust: parsing LilyPond's own `textedit:` URIs
correctly, resolving the `CHAR`/`COLUMN` unit hazard, and building the bidirectional `SourceMap`.
This page names every hop between a musician's click and an editor jump — and back — so a future
change to any one of them can find its neighbours.

---

## The two directions, and the six hops each one crosses

**Click → source** (a musician clicks a notehead):

```text
1. Browser hit-test        the webview resolves event.target to a real DOM node — not LilyForge
                            logic, the same way any "which button was clicked" event isn't.
2. svgAnchors.ts            walk up from event.target to the nearest ancestor <a> whose href
   nearestTextEditAnchor    starts with "textedit:" — a prefix check for identification only.
3. svgAnchors.ts             count that anchor's position among every such anchor in the same
   elementIndexOf           inlined SVG, in document order → an element-index, a plain integer.
4. pointClickActions.ts      dispatch pointclick/at-region { build, region: { artifact-index,
   resolveRegionToSource    element-index } } over the bridge.
5. handlers.rs                handle_pointclick_at_region -> PreviewState::at_region ->
   (lilybridge)              SourceMap::at_indices(artifact_index, element_index) -> Option<Span>
                              -> resolved to a SourcePositionDto { uri, position }.
6. pointClickActions.ts      openFileAtPosition(root, path, position, groupId, client, lsp) —
   openRegionAtSource        opens (or focuses) the tab and reveals the position in Monaco.
```

**Source → highlight** (the musician moves the cursor):

```text
1. Monaco                  editor.onDidChangeCursorPosition fires.
2. usePointClickSync.ts     debounced 150ms, converts the cursor's Monaco position to an LSP-style
                            { line, character } and the open document's file:// URI.
3. pointClickActions.ts     dispatch pointclick/at-source { build, position } over the bridge.
   resolveSourceToRegions
4. handlers.rs                handle_pointclick_at_source -> PreviewState::at_source -> resolves
   (lilybridge)              the URI + position to a byte-offset Span -> SourceMap::at(span) ->
                              every SvgRegion whose entry matches, one-to-many.
5. previewStore.ts            every returned region is stored — never truncated to a first one
                              (a chord's notes, a spanner's broken pieces).
6. PreviewPage.tsx             for each mounted page, textEditAnchors(root) is walked and the
   (highlight effect)         `lf-preview-highlight` class toggled on exactly the matching anchors.
```

Both directions bottom out in the same Rust type doing the same, single-sourced lookup —
`lilybuild::pointclick::SourceMap::at`/`at_region` — reached two different ways
(`pointclick/at-source`/`pointclick/at-region`) for the two different questions a musician asks.
Neither direction ever computes a position; both only ever *ask* for one.

## Why the frontend never decodes a `textedit:` URI

`docs/adr/0004-logic-in-rust.md`'s discipline is sharpest exactly here: "just parse the href and
compute the position" is a five-minute temptation, and it would silently reintroduce the exact
`CHAR`/byte-offset confusion `crates/lilybuild/src/pointclick.rs`'s own module doc spends several
paragraphs documenting as *empirically measured, not assumed* (GNU LilyPond 2.26.0, `CHAR` is a
0-based **code-point** index, not a byte offset, despite the name). `TexteditUri::parse` and
`TexteditUri::to_span` are the one place this conversion happens, ever, in the whole ecosystem.

`apps/lilyforge/src/preview/pointclick/svgAnchors.ts` therefore does exactly one thing with an
`href`: check whether it starts with the literal string `"textedit:"`, for element identification.
It never splits on `:`, never percent-decodes, never reads a `LINE`/`CHAR`/`COLUMN` field. A
dedicated ESLint rule (`apps/lilyforge/eslint.config.js`, scoped to `src/preview/**`) mechanically
flags a URI-decoding call or a `textedit:`-matching regex anywhere in that tree, and
`noGeometryLint.test.ts` proves it actually fires — not merely that it is configured.

## Why the frontend never reads a `transform` attribute either

The same rule flags reading an SVG element's own `transform` attribute. Zoom and pan are
presentation: `apps/lilyforge/src/preview/pages/PreviewPage.tsx` sizes each page's wrapper with a
plain `width`/`height` computed from the user's own zoom/fit-mode state, and lets the browser scale
the inlined, unmodified SVG to fill it — CSS the application writes, never a value read back out of
the rendered document. `docs/adr/0007-svg-primary-backend.md` is what makes this possible at all:
vector output scales losslessly, so no `transform: scale(...)` bookkeeping is needed on top of a
plain sized container.

## Why `lilybridge` re-derives its own `SourceMap`, rather than reusing a build's cached one

The obvious design — reuse `lilybuild::cache::CachedOutcome.source_map`, already computed once per
build — does not work. `lilybuild::scheduler::Scheduler::request` builds that `SourceMap` against
a `Vfs` local to its own `dispatch` function, which is dropped the moment `request` returns; every
`Span` inside it therefore names a `FileId` from a `Vfs` instance that no longer exists by the time
a `pointclick/*` request could ask about it.

`crates/lilybridge/src/preview.rs`'s `PreviewState` instead retains its **own** `Vfs`, for the
life of the session, and calls `SourceMap::build` a second time against it — from
`run_tracked_build`'s own background task, right after a build completes, over the build's full,
**unfiltered** `outcome.artifacts` slice (so `SvgRegion::artifact_index` agrees with the position
the frontend already knows from `BuildOutcomeDto.artifacts`). This is not a reimplementation:
nothing in `preview.rs` parses a `textedit:` URI or an SVG `<a>` element itself — that is entirely
`lilybuild::pointclick::SourceMap::build`'s own, already-tested code, invoked a second time because
the alternative (keeping the scheduler's own `Vfs` alive past its function) is not available
through `lilybuild`'s public API. See `crates/lilybridge/src/preview.rs`'s own module doc for the
full reasoning, including why re-reading a handful of SVG files a second time is cheap.

## The one identification mechanism, projected three times

`lilybuild::pointclick::SvgRegion { artifact_index: usize, element_index: usize }` is the single
source of truth for "which rendered element". It crosses three boundaries, each a thin, direct
projection of the same two numbers — never reinvented:

| Layer | Type | Field names |
|---|---|---|
| `lilybuild` (Rust, internal) | `SvgRegion` | `artifact_index`, `element_index` (`pub(crate)`, read via `SvgRegion::artifact_index()`/`element_index()`) |
| `lilybridge` (wire, JSON) | `SvgRegionDto` | `artifact-index`, `element-index` (kebab-case) |
| `apps/lilyforge` (TypeScript) | `SvgRegionDto` (generated) | `'artifact-index'`, `'element-index'` |

`artifact_index` is a position in `outcome.artifacts` — the exact array `BuildOutcomeDto.artifacts`
projects, in the same order — so the frontend never needs a separate handle-to-index lookup: it
already has that array from the Build Manager's own history. `element_index` is a position among an
SVG document's own `textedit:` anchors, in document order — computed identically by
`lilybuild::pointclick::textedit_hrefs` (Rust, scanning the raw SVG text) and
`apps/lilyforge/src/preview/pointclick/svgAnchors.ts::textEditAnchors` (TypeScript, walking the live
DOM), which is exactly why the two sides agree without either one telling the other what it
computed.

## Through includes, for free

A click inside music defined in an included file opens that included file, not the entry point, and
that needs no special handling anywhere in this chain. `TexteditUri::to_span` already resolves every
`textedit:` URI's own `FILE` field to whichever file LilyPond actually attributed the position to —
the included file, when the note came from an `\include` — before a `SourceMapEntry` is ever
created. `SourcePositionDto.uri` therefore already names the right file by the time
`openRegionAtSource` reads it; `relativeToRoot` and `openFileAtPosition`
(`apps/lilyforge/src/editor/sync/fileSync.ts`) do the rest exactly as they would for any other file.

## Testing this end to end

- `crates/lilybuild/src/pointclick.rs`'s own unit tests — the two unit systems, a two-page score
  resolving one span to two regions, and `at_indices` agreeing with `at_region`.
- `crates/lilybridge/src/preview.rs`'s unit tests — `PreviewState` end to end against synthetic
  fixtures, including the symlink-resolution edge case a real project root can hit.
- `crates/lilybridge/src/handlers.rs::a_real_build_lets_shell_state_serve_the_artifact_and_
  resolve_pointclick_both_ways` — a **genuine** `lilypond` build, both `pointclick/*` directions,
  against real output. No synthetic fixture stands in for this one.
- `apps/lilyforge/src/preview/pointclick/svgAnchors.test.ts` — the DOM-structural half, including
  the "must not walk past `root`" case (a click inside one page must never resolve to a different
  page's anchor).
- `apps/lilyforge/src/preview/noGeometryLint.test.ts` — the lint proof itself.
