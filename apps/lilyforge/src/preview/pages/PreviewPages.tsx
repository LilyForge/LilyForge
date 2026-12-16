// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The multi-page, virtualised renderer: continuous-scroll or single-page layout, fit-to-
 * width/fit-to-page/free zoom, and only the pages within the viewport (plus a small overscan)
 * ever mounted — see `virtualization.ts`'s own doc for why this is a dedicated, hand-written
 * windowing approach rather than `react-aria-components`' `Virtualizer`/`ListLayout`.
 *
 * Owns the DOM measurement (`ResizeObserver`, `scrollTop`) and the point-and-click wiring
 * (`onAnchorClick` -> `pointClickActions.openRegionAtSource`); `PreviewPage.tsx` owns fetching and
 * inlining one page's own SVG.
 */

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { build } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';
import { clampZoom, usePreviewStore } from '../previewStore.js';
import { openRegionAtSource } from '../pointclick/pointClickActions.js';
import { log } from '../../log.js';
import {
  PLACEHOLDER_ASPECT_RATIO,
  layoutPages,
  pageAtScrollTop,
  pageHeight,
  totalHeight,
  visibleArtifactIndices,
  type PageLayout,
} from './virtualization.js';
import { goToPage } from './pageNavigation.js';
import { scorePageIndices } from './scorePages.js';
import {
  anchorAt,
  pageBoxes,
  pointOf,
  type ContentSize,
  type PageBox,
  type ZoomAnchor,
} from './zoomAnchor.js';
import { PreviewPage } from './PreviewPage.js';
import { PreviewContextMenu } from '../contextmenu/PreviewContextMenu.js';
import type { PreviewContextTarget } from '../contextmenu/previewContextTarget.js';
import { GeometryOverlayLayer } from '../../overlay/GeometryOverlayLayer.js';
import { useOverlayStore } from '../../overlay/overlayStore.js';
import { useGrobHover } from '../hover/useGrobHover.js';
import { GrobHoverCard } from '../hover/GrobHoverCard.js';
import { GrobHoverHighlight } from '../hover/GrobHoverHighlight.js';
import './PreviewPages.css';

/** How far beyond the viewport, in CSS pixels, a page is still mounted — enough that a fast
 * scroll does not visibly flash an empty placeholder before the next page's fetch resolves,
 * without mounting so much that the "does not mount 200 full-resolution SVGs at once" stops
 * being true. */
const OVERSCAN_PX = 1200;

/** While zooming, how far beyond the viewport a mounted page is still painted. */
const ZOOM_PAINT_MARGIN_PX = 64;

/** How long after the last zoom change every mounted page is painted again — longer than the gap
 * between two ticks of a gesture. */
export const ZOOM_SETTLE_MS = 200;

/**
 * Mark the page slots outside the viewport, which `PreviewPages.css` leaves unpainted.
 *
 * WebKit lays an SVG's text out afresh at every change of scale, and the overscan keeps pages
 * mounted that nobody can see: a page of prose just out of view was enough to drop a zoom's
 * frames. An attribute rather than a prop, because it has to be in place before the zoom's own
 * measurements force a layout.
 */
function markOffscreenSlots(
  content: Element,
  layouts: readonly PageLayout[],
  scrollTop: number,
  viewportHeight: number,
): void {
  const onScreen = new Set(
    visibleArtifactIndices(layouts, scrollTop, viewportHeight, ZOOM_PAINT_MARGIN_PX),
  );
  // The slots are the content box's own children; a search through the inlined SVGs under them
  // would walk thousands of elements on every tick. Single-page mode's content has no slots.
  for (const slot of content.children) {
    const index = slot.getAttribute('data-artifact-index');
    if (index !== null) {
      slot.toggleAttribute('data-offscreen', !onScreen.has(Number(index)));
    }
  }
}

function paintEverySlot(content: Element): void {
  for (const slot of content.children) {
    slot.removeAttribute('data-offscreen');
  }
}

/** A spot in the document (zoom-invariant — see `zoomAnchor.ts`) paired with the point on screen it
 * is to be held at, in raw client coordinates. Client coordinates rather than anything already
 * relative to a box because *which* box, measured *when*, is the correction's own business: the
 * anchor is taken against one layout and applied against another. */
interface AnchoredPoint {
  anchor: ZoomAnchor;
  clientX: number;
  clientY: number;
}

export interface PreviewPagesProps {
  /** `BuildHistoryEntryDto.outcome.artifacts`, **unfiltered** — every SVG page's `artifactIndex`
   * below is its position in exactly this array, matching `SvgRegion.artifact_index` (see
   * `pointclick/svgAnchors.ts`'s own doc for why that specific index matters). */
  artifacts: readonly build.ArtifactHandleDto[];
  buildId: string;
  client: BridgeClient | undefined;
  lsp: LspClient | undefined;
  projectRoot: string | undefined;
  groupId: string;
}

interface SvgPage {
  index: number;
  artifact: build.ArtifactHandleDto;
}

export function PreviewPages({
  artifacts,
  buildId,
  client,
  lsp,
  projectRoot,
  groupId,
}: PreviewPagesProps): React.JSX.Element {
  const { t } = useTranslation();
  const session = usePreviewStore((store) => store.session);
  const highlightedRegions = usePreviewStore((store) => store.highlightedRegions);
  const setScrollPosition = usePreviewStore((store) => store.setScrollPosition);
  const setZoomFactor = usePreviewStore((store) => store.setZoomFactor);

  // The pages to show (`scorePages.ts`), each paired with its position in the build's own
  // *unfiltered* artifact list — that position, not this array's own index, is
  // `SvgRegion.artifact_index` (see this file's own doc). Building the pair once here means every
  // lookup below is a plain object read, never a re-index into `artifacts` that TypeScript
  // (correctly, under `noUncheckedIndexedAccess`) cannot prove in range.
  const svgPages = useMemo<SvgPage[]>(
    () =>
      scorePageIndices(artifacts).flatMap((index) => {
        const artifact = artifacts[index];
        return artifact ? [{ index, artifact }] : [];
      }),
    [artifacts],
  );
  const svgArtifactIndices = useMemo(() => svgPages.map((page) => page.index), [svgPages]);
  const artifactByIndex = useMemo(
    () => new Map(svgPages.map((page) => [page.index, page.artifact])),
    [svgPages],
  );

  const [measuredAspectRatios, setMeasuredAspectRatios] = useState<Record<number, number>>({});
  const handleMeasuredAspectRatio = useCallback((artifactIndex: number, aspectRatio: number) => {
    setMeasuredAspectRatios((previous) =>
      previous[artifactIndex] === aspectRatio ? previous : { ...previous, [artifactIndex]: aspectRatio },
    );
  }, []);

  // The Geometry Overlay's own alignment measurement —
  // see `overlay/GeometryOverlayLayer.tsx`'s own doc for why this is the same kind of
  // presentation-only reading `handleMeasuredAspectRatio` above already does. Keyed per page
  // (`artifactIndex`), since every page's SVG has its own intrinsic size.
  const [measuredViewBoxes, setMeasuredViewBoxes] = useState<
    Record<number, { width: number; height: number }>
  >({});
  const handleMeasuredViewBox = useCallback(
    (artifactIndex: number, viewBox: { width: number; height: number }) => {
      setMeasuredViewBoxes((previous) => ({ ...previous, [artifactIndex]: viewBox }));
    },
    [],
  );

  const containerRef = useRef<HTMLDivElement | null>(null);
  // The scrollable *content* element inside `containerRef` (`.lf-preview-pages__scroll-content` or
  // `.lf-preview-pages__single-page` below) — the frame of reference every anchor measurement is
  // taken in. Deliberately not `containerRef` itself: `.lf-preview-pages` carries its own
  // `padding`, which does not scale with the zoom, so anchoring at its edge silently treats that
  // fixed padding as if it scaled too. Measuring from the content box's own corner cancels it out
  // by construction, whatever the CSS sets it to — the same reason qpageview measures against
  // `layoutPosition()` rather than the viewport's corner.
  const contentRef = useRef<HTMLDivElement | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewport, setViewport] = useState({ width: 0, height: 0 });

  useEffect(() => {
    const element = containerRef.current;
    if (!element) {
      return;
    }
    const observer = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) {
        setViewport({ width: entry.contentRect.width, height: entry.contentRect.height });
      }
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, []);

  const widthFor = useCallback(
    (aspectRatio: number): number => {
      if (session.fitMode === 'page') {
        return viewport.height * aspectRatio;
      }
      const zoom = session.fitMode === 'free' ? session.zoom : 1;
      return viewport.width * zoom;
    },
    [session.fitMode, session.zoom, viewport.width, viewport.height],
  );

  const heightFor = useCallback(
    (aspectRatio: number): number => {
      if (session.fitMode === 'page') {
        return viewport.height;
      }
      return pageHeight(widthFor(aspectRatio), aspectRatio);
    },
    [session.fitMode, viewport.height, widthFor],
  );

  const layouts = useMemo(() => {
    const heights = svgArtifactIndices.map((artifactIndex) =>
      heightFor(measuredAspectRatios[artifactIndex] ?? PLACEHOLDER_ASPECT_RATIO),
    );
    return layoutPages(svgArtifactIndices, heights);
  }, [svgArtifactIndices, measuredAspectRatios, heightFor]);

  // ## Zoom, ported from Frescobaldi
  //
  // Everything from here to `requestZoom` below exists to give this renderer the one primitive
  // Frescobaldi's score view is built around: `View.setZoomFactor(factor, pos)`
  // (`qpageview/view.py`), a single entry point that *every* zoom path goes through — pinch,
  // ctrl+wheel, the toolbar's +/- buttons, fit-width/fit-page — and which keeps one chosen spot
  // fixed on screen while the layout changes underneath it. Frescobaldi's own pinch handler
  // contains no anchoring arithmetic at all precisely because that primitive already has it.

  /** The rendered width of every page, in the same top-to-bottom order as `layouts` — the other
   * half of what a `PageBox` needs, and (as its widest entry) what the scroll content box itself
   * has to be sized to. */
  const pageWidths = useMemo(
    () =>
      svgArtifactIndices.map((artifactIndex) =>
        widthFor(measuredAspectRatios[artifactIndex] ?? PLACEHOLDER_ASPECT_RATIO),
      ),
    [svgArtifactIndices, measuredAspectRatios, widthFor],
  );

  // Widened past `viewport.width` only once a zoomed page actually needs it: `.lf-preview-pages__
  // page-slot` is centred with `left: 50%; translate: -50%` (see that class's own CSS doc), which —
  // when this wrapper stays at its CSS default `width: 100%` — makes a page wider than the viewport
  // overflow it symmetrically on *both* sides as a plain visual offset, not as real block layout.
  // Browsers give `overflow: auto` no `scrollLeft` range into that kind of before-the-box overflow
  // at all, so half of a zoomed page is simply unreachable. Sizing this wrapper to the widest page
  // turns that visual overflow into ordinary block overflow, restoring the full, symmetric
  // `[0, scrollWidth - clientWidth]` range.
  //
  // Measured across *every* page rather than only the mounted ones: a content box that changed
  // width as pages scrolled in and out would move every page's centred `left` under an anchor that
  // had just been taken against it.
  const contentWidth = useMemo(
    () => Math.max(viewport.width, ...pageWidths),
    [viewport.width, pageWidths],
  );

  // The single-page layout mode's own current page and its rendered size. Computed here, above the
  // hooks that need it, rather than only inside that mode's own JSX branch further down: zoom
  // anchoring works in both layout modes, and no hook may be declared after this component's early
  // return for the single-page branch.
  const singlePageIndex = Math.min(
    Math.max(session.scrollPosition.page - 1, 0),
    Math.max(svgPages.length - 1, 0),
  );
  const singlePage = svgPages[singlePageIndex];
  const singleAspectRatio = singlePage
    ? (measuredAspectRatios[singlePage.index] ?? PLACEHOLDER_ASPECT_RATIO)
    : PLACEHOLDER_ASPECT_RATIO;
  const singleWidth = widthFor(singleAspectRatio);
  const singleHeight = heightFor(singleAspectRatio);

  /** The laid-out geometry an anchor is taken against and restored through — qpageview's
   * `PageLayout` in the only two respects `zoomAnchor.ts` needs: where each page is, and how big
   * the whole content box is. Single-page mode is the degenerate one-box case, where the content
   * element *is* the page. */
  const geometry = useMemo<{ boxes: PageBox[]; content: ContentSize }>(
    () =>
      session.layoutMode === 'single'
        ? {
            boxes: [{ left: 0, top: 0, width: singleWidth, height: singleHeight }],
            content: { width: singleWidth, height: singleHeight },
          }
        : {
            boxes: pageBoxes(layouts, pageWidths, contentWidth),
            content: { width: contentWidth, height: totalHeight(layouts) },
          },
    [session.layoutMode, singleWidth, singleHeight, layouts, pageWidths, contentWidth],
  );

  /** The zoom factor the layout is *currently rendering at*, whatever fit mode produced it —
   * qpageview's `zoomFactor()`, which is a property of the page layout rather than of the view
   * mode, and is why its pinch handler can start from it unconditionally.
   *
   * Derived from the page's own rendered width rather than read from `session.zoom`, which only
   * means anything in `fitMode: 'free'`: starting a pinch from the default fit-width mode against
   * a stale `session.zoom` is exactly the "wrong zoom on release" bug this feature had. The
   * conversion is exact, since `widthFor`'s `'free'` branch is itself `viewport.width * zoom`. */
  const effectiveZoom = useMemo(() => {
    const index =
      session.layoutMode === 'single'
        ? 0
        : geometry.boxes.findIndex((box) => scrollTop < box.top + box.height);
    const box = geometry.boxes[index] ?? geometry.boxes[geometry.boxes.length - 1];
    if (viewport.width > 0 && box && box.width > 0) {
      return box.width / viewport.width;
    }
    return session.fitMode === 'free' ? session.zoom : 1;
  }, [geometry, scrollTop, viewport.width, session.layoutMode, session.fitMode, session.zoom]);

  // Mirrors of the three values above for the raw gesture listeners, which must not be re-attached
  // mid-gesture and therefore cannot close over render values. Advanced once per commit, by the
  // second `useLayoutEffect` below.
  const geometryRef = useRef(geometry);
  const layoutsRef = useRef(layouts);
  const effectiveZoomRef = useRef(effectiveZoom);
  /** The spot to hold fixed through the zoom change `requestZoom` has just asked for, captured
   * against the pre-zoom layout and consumed by the correction effect below once the post-zoom one
   * has landed. */
  const pendingAnchorRef = useRef<AnchoredPoint | undefined>(undefined);
  /** The viewport centre, re-measured every commit — the fallback for a zoom change that arrives
   * with no anchor of its own (the toolbar's buttons write straight to the store), and qpageview's
   * own default for `keepCentered(pos=None)`. */
  const centreAnchorRef = useRef<AnchoredPoint | undefined>(undefined);
  /** The zoom the current pinch gesture started from, since `GestureEvent.scale` is cumulative
   * from that same instant — qpageview's `_pinchStartFactor`. */
  const zoomAtGestureStartRef = useRef(1);
  /** The pages held mounted for the duration of a pinch, on top of whatever is currently visible —
   * see `handleGestureStart` below for why a gesture must not be allowed to unmount the page under
   * the fingers. `undefined` whenever no gesture is in progress. */
  const [pinnedArtifactIndices, setPinnedArtifactIndices] = useState<readonly number[] | undefined>(
    undefined,
  );

  /** qpageview's `View.setZoomFactor(factor, pos)`: zoom to `factor`, keeping the document spot
   * currently under `clientPoint` (or under the viewport centre) where it is. The anchor is taken
   * here, against the layout still on screen; the correction that uses it runs in the
   * `useLayoutEffect` below, once the re-laid-out pages exist. */
  const requestZoom = useCallback(
    (factor: number, clientPoint?: { x: number; y: number }) => {
      const element = containerRef.current;
      const content = contentRef.current;
      if (!element || !content) {
        return;
      }
      // The same clamp `setZoomFactor` itself applies (`previewStore.ts`), applied here too so the
      // no-op check below and `effectiveZoomRef` agree with what the store will actually hold.
      const next = clampZoom(factor);
      // qpageview's own `if factor != self._pageLayout.zoomFactor` guard: at a clamp bound, or on
      // the first tick of a gesture (where `scale` is still 1), there is nothing to do — and doing
      // it anyway would re-render, and re-anchor, for no change at all.
      if (next === effectiveZoomRef.current) {
        return;
      }
      const containerRect = element.getBoundingClientRect();
      const contentRect = content.getBoundingClientRect();
      const point = clientPoint ?? {
        x: containerRect.left + containerRect.width / 2,
        y: containerRect.top + containerRect.height / 2,
      };
      const { boxes, content: contentSize } = geometryRef.current;
      pendingAnchorRef.current = {
        anchor: anchorAt(boxes, contentSize, {
          x: point.x - contentRect.left,
          y: point.y - contentRect.top,
        }),
        clientX: point.x,
        clientY: point.y,
      };
      effectiveZoomRef.current = next;
      setZoomFactor(next);
    },
    [setZoomFactor],
  );

  // Trackpad pinch-to-zoom, and its ctrl+wheel equivalent. A port of Frescobaldi's own handler
  // (`qpageview/view.py::pinchGesture`), whose entire body is:
  //
  //     if changeFlags & QPinchGesture.ChangeFlag.ScaleFactorChanged:
  //         factor = gesture.property("totalScaleFactor")
  //         if not self._pinchStartFactor:
  //             self._pinchStartFactor = self.zoomFactor()
  //         self.setZoomFactor(self._pinchStartFactor * factor,
  //                            self.mapFromGlobal(gesture.hotSpot().toPoint()))
  //
  // Three properties carry over from it, and they are the whole design:
  //
  // 1. The zoom is committed for real on *every* tick, against the real, re-laid-out pages. There
  //    is no live approximation to be reconciled with a different final result at the end, so there
  //    is nothing that can jump when the fingers lift — Frescobaldi's gesture-finished branch does
  //    nothing but clear its start factor, and `handleGestureEnd` here does little more.
  // 2. `scale` is cumulative from the gesture's own start (WebKit documents `GestureEvent.scale` as
  //    such; it is the exact analogue of Qt's `totalScaleFactor`), so it always multiplies the zoom
  //    captured *once* at `gesturestart` — never the previous tick's result, which would compound
  //    the factor once per event.
  // 3. That starting zoom is the one the layout is actually rendering at (`effectiveZoom`), not
  //    `session.zoom`.
  //
  // `gesturestart`/`gesturechange`/`gestureend` are WebKit's own non-standard trio and the only
  // trackpad-pinch mechanism its engines expose — a real pinch on this app's WKWebView runtime does
  // *not* produce the sustained `wheel`+`ctrlKey` stream Chromium does (measured: one `wheel` event,
  // `deltaY` -0.099, across an eight-second gesture). `wheel`+`ctrlKey` is kept beneath it as the
  // fallback for engines where the trio does not exist at all.
  //
  // Bound with raw, non-passive `addEventListener`s rather than JSX props: React registers its root
  // `wheel` listener as passive, so `preventDefault()` inside a JSX `onWheel` is silently ignored —
  // and without it the gesture would zoom this view *and* trigger the WebView's own whole-page
  // pinch-zoom at the same time. The WebKit trio has no JSX prop at all.
  useEffect(() => {
    const element = containerRef.current;
    if (!element) {
      return;
    }
    // `GestureEvent.scale`, `.clientX` and `.clientY` are WebKit-only and absent from the standard
    // DOM typings this project's `lib.dom.d.ts` carries — narrowed here rather than declared
    // globally for three fields this one file uses.
    const scaleOf = (event: Event): number | undefined => (event as Event & { scale?: number }).scale;
    const clientPointOf = (event: Event): { x: number; y: number } | undefined => {
      const pointer = event as Event & { clientX?: number; clientY?: number };
      return typeof pointer.clientX === 'number' && typeof pointer.clientY === 'number'
        ? { x: pointer.clientX, y: pointer.clientY }
        : undefined;
    };
    const handleWheel = (event: WheelEvent) => {
      if (!event.ctrlKey) {
        return;
      }
      event.preventDefault();
      requestZoom(effectiveZoomRef.current * Math.exp(-event.deltaY * 0.01), {
        x: event.clientX,
        y: event.clientY,
      });
    };
    const handleGestureStart = (event: Event) => {
      event.preventDefault();
      zoomAtGestureStartRef.current = effectiveZoomRef.current;
      // Freeze the mounted page set for the duration of the gesture. WebKit dispatches
      // `gesturechange` to the node it hit-tested at `gesturestart`, so if the page under the
      // fingers were unmounted mid-gesture — which virtualization would do the moment a zoom step
      // moved it out of the overscan window — every later event would be delivered to a detached
      // node and never reach this listener, stalling the gesture partway through. Pinning costs
      // nothing at the moment it happens (it is exactly the set already mounted, so the render it
      // schedules changes no DOM) and removes that whole failure mode from the live-commit design.
      setPinnedArtifactIndices(
        visibleArtifactIndices(
          layoutsRef.current,
          element.scrollTop,
          element.clientHeight,
          OVERSCAN_PX,
        ),
      );
    };
    const handleGestureChange = (event: Event) => {
      event.preventDefault();
      const scale = scaleOf(event);
      if (typeof scale === 'number') {
        requestZoom(zoomAtGestureStartRef.current * scale, clientPointOf(event));
      }
    };
    const handleGestureEnd = (event: Event) => {
      event.preventDefault();
      // The final scale, applied the same way every intermediate one was — not a separate "commit"
      // step: by this point the zoom is already where the last `gesturechange` put it, and this is
      // only the last tick of the same stream.
      const scale = scaleOf(event);
      if (typeof scale === 'number') {
        requestZoom(zoomAtGestureStartRef.current * scale, clientPointOf(event));
      }
      setPinnedArtifactIndices(undefined);
    };
    element.addEventListener('wheel', handleWheel, { passive: false });
    element.addEventListener('gesturestart', handleGestureStart, { passive: false });
    element.addEventListener('gesturechange', handleGestureChange, { passive: false });
    element.addEventListener('gestureend', handleGestureEnd, { passive: false });
    return () => {
      element.removeEventListener('wheel', handleWheel);
      element.removeEventListener('gesturestart', handleGestureStart);
      element.removeEventListener('gesturechange', handleGestureChange);
      element.removeEventListener('gestureend', handleGestureEnd);
    };
    // `session.layoutMode` is a real dependency, not an exhaustive-deps formality: continuous and
    // single-page mode render two different container elements sharing this one `containerRef`, so
    // a mode switch swaps which DOM node it points at — without re-running, these listeners would
    // stay attached to the now-unmounted old one.
  }, [requestZoom, session.layoutMode]);

  // Restore the persisted/incoming scroll position once per build shown, converted through the
  // current (possibly still placeholder-based) layout — a best-effort restoration, refined as
  // real pages get measured and the layout above recomputes.
  //
  // `useLayoutEffect`, not `useEffect`: this runs after the DOM has the new (taller/shorter) page
  // sizes but *before* the browser paints them — `useEffect` instead would let that first frame
  // paint with the resized pages still at the *old* `scrollTop`, a visible flash of the wrong
  // content before this correction lands a frame later.
  const restoredForBuild = useRef<string | undefined>(undefined);
  useLayoutEffect(() => {
    const element = containerRef.current;
    if (!element || session.layoutMode !== 'continuous' || restoredForBuild.current === buildId) {
      return;
    }
    const target = layouts[session.scrollPosition.page - 1];
    if (target) {
      element.scrollTop = target.top + target.height * session.scrollPosition.fraction;
      restoredForBuild.current = buildId;
    }
  }, [buildId, layouts, session.layoutMode, session.scrollPosition]);

  // Re-anchor the scroll position on every zoom or fit-mode change — the second half of
  // qpageview's `View.keepCentered` (`zoomAnchor.ts`'s own doc carries the first half, and why the
  // anchor is a page-relative fraction rather than a pixel offset).
  //
  // `requestZoom` above has already captured the anchor against the *pre*-zoom layout; by the time
  // this effect runs, `geometry` is the *post*-zoom one, and the whole correction is the difference
  // between where that anchor now is and where the point it was taken from currently sits. Writing
  // it as a `+=` on the live `scrollLeft`/`scrollTop` (rather than an absolute target computed from
  // the container's own edge) is what makes the container's non-scaling `padding` and the content
  // box's horizontal centring drop out of the arithmetic entirely — both are already inside the
  // freshly measured `contentRect`. The browser clamps the result to the real scroll range, exactly
  // as `QScrollBar::setValue` does for qpageview.
  //
  // A zoom change this component did not originate — the toolbar's own +/- buttons and its
  // fit-width/fit-page switches, which write to the store directly — arrives here with no pending
  // anchor at all, and falls back to `centreAnchorRef`: the viewport centre, measured against the
  // previous commit's geometry. That is precisely qpageview's own default, `keepCentered(pos=None)`
  // using `self.viewport().rect().center()`.
  //
  // `useLayoutEffect`, not `useEffect`: `useEffect` is deferred until after paint, so the browser is
  // free to show one frame with the pages already resized but the scroll not yet corrected — and
  // that single frame *is* the "jumps on release" symptom. `useLayoutEffect` runs after the DOM
  // update and before paint, so the only frame ever shown is the corrected one.
  //
  // Pages out of view are marked first, from the scroll position of the previous commit: reading
  // the live one, or measuring anything, would lay out the very pages being left out.
  const committedViewRef = useRef({ layouts, scrollTop: 0, height: 0 });
  /** Pending from a zoom change until {@link ZOOM_SETTLE_MS} after the last one. */
  const zoomSettleRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(
    () => () => {
      clearTimeout(zoomSettleRef.current);
    },
    [],
  );
  const previousZoomKey = useRef(`${session.fitMode}:${String(session.zoom)}`);
  useLayoutEffect(() => {
    const element = containerRef.current;
    const content = contentRef.current;
    const zoomKey = `${session.fitMode}:${String(session.zoom)}`;
    const changed = previousZoomKey.current !== zoomKey;
    previousZoomKey.current = zoomKey;
    const pending = pendingAnchorRef.current;
    pendingAnchorRef.current = undefined;
    const anchored = pending ?? centreAnchorRef.current;
    if (!changed || !element || !content || !anchored) {
      return;
    }
    const view = committedViewRef.current;
    markOffscreenSlots(content, view.layouts, view.scrollTop, view.height);
    clearTimeout(zoomSettleRef.current);
    zoomSettleRef.current = setTimeout(() => {
      zoomSettleRef.current = undefined;
      // The ref rather than `content`: a layout-mode switch may have replaced that element.
      if (contentRef.current) {
        paintEverySlot(contentRef.current);
      }
    }, ZOOM_SETTLE_MS);
    const contentRect = content.getBoundingClientRect();
    const target = pointOf(geometry.boxes, geometry.content, anchored.anchor);
    element.scrollLeft += target.x - (anchored.clientX - contentRect.left);
    element.scrollTop += target.y - (anchored.clientY - contentRect.top);
  }, [session.fitMode, session.zoom, geometry]);

  // Move the refs the raw gesture listeners read (they must not re-attach mid-gesture, so they
  // cannot close over render values) forward to what was just committed, and re-measure the
  // fallback centre anchor.
  //
  // Declared *after* the correction effect above deliberately: effects run in declaration order
  // within one commit, so on a zoom change that one still sees the previous commit's geometry —
  // which is exactly the pre-zoom layout its anchor was taken against — and only then does this one
  // move everything forward.
  //
  // No dependency array: the centre anchor has to track ordinary scrolling too, and `handleScroll`
  // below already re-renders this component on every scroll tick, so measuring here costs no more
  // often than that path already does.
  useLayoutEffect(() => {
    geometryRef.current = geometry;
    layoutsRef.current = layouts;
    effectiveZoomRef.current = effectiveZoom;
    const element = containerRef.current;
    const content = contentRef.current;
    if (!element || !content) {
      return;
    }
    const containerRect = element.getBoundingClientRect();
    const contentRect = content.getBoundingClientRect();
    const clientX = containerRect.left + containerRect.width / 2;
    const clientY = containerRect.top + containerRect.height / 2;
    centreAnchorRef.current = {
      anchor: anchorAt(geometry.boxes, geometry.content, {
        x: clientX - contentRect.left,
        y: clientY - contentRect.top,
      }),
      clientX,
      clientY,
    };
    const view = { layouts, scrollTop: element.scrollTop, height: element.clientHeight };
    committedViewRef.current = view;
    // Mid-zoom, the correction above or a scroll may have brought a page into view: mark again
    // against where the view now is, before this commit is painted.
    if (zoomSettleRef.current !== undefined) {
      markOffscreenSlots(content, view.layouts, view.scrollTop, view.height);
    }
  });

   /** The press that opened the context menu, or `null` when it is closed. Held here rather than per page: exactly one menu is open
   * at a time, whichever page was pressed. */
  const [contextTarget, setContextTarget] = useState<PreviewContextTarget | null>(null);

  // The same 1-based page number `GeometryOverlayLayer` is given below — the Nth SVG artifact, in
  // build-artifact order (see that component's own doc for why this is the real, page-break-aware
  // number `grob/hit-test` indexes by). `1` is the harmless fallback for a target whose artifact
  // is no longer in this build's list at all, which `grob/hit-test` answers empty for.
  const contextArtifactPosition = contextTarget
    ? svgArtifactIndices.indexOf(contextTarget.artifactIndex)
    : -1;
  const contextPage = contextArtifactPosition >= 0 ? contextArtifactPosition + 1 : 1;

  const closeContextMenu = useCallback(() => {
    setContextTarget(null);
  }, []);

  // The hover card (`hover/useGrobHover.ts`): never while a context menu is open — the menu
  // already answers the same question for the same point, at more length.
  const hoverInfo = useOverlayStore((store) => store.hoverInfo);
  const pageOf = useCallback(
    (artifactIndex: number) => svgArtifactIndices.indexOf(artifactIndex) + 1,
    [svgArtifactIndices],
  );
  const {
    hover,
    move: handleHoverMove,
    dismiss: dismissHover,
  } = useGrobHover({ client, buildId, pageOf, enabled: hoverInfo && contextTarget === null });
  const hoveredBox = hover?.hits[0]?.box;

  const openContextMenu = useCallback(
    (target: PreviewContextTarget) => {
      dismissHover();
      setContextTarget(target);
    },
    [dismissHover],
  );

  // The card is pinned to where the pointer rested on screen; once the page moves under it, it
  // names a grob that is no longer there.
  useEffect(() => {
    dismissHover();
  }, [session.fitMode, session.zoom, session.layoutMode, singlePageIndex, dismissHover]);

  const handleScroll = useCallback(() => {
    const element = containerRef.current;
    if (!element) {
      return;
    }
    dismissHover();
    const top = element.scrollTop;
    setScrollTop(top);
    const current = pageAtScrollTop(layouts, top);
    if (current) {
      const pageNumber = svgArtifactIndices.indexOf(current.artifactIndex) + 1;
      const fraction = current.height > 0 ? (top - current.top) / current.height : 0;
      setScrollPosition({ page: pageNumber, fraction: Math.min(1, Math.max(0, fraction)) });
    }
  }, [layouts, svgArtifactIndices, setScrollPosition, dismissHover]);

  // The "sync" toggle: once a build's point-and-click map has resolved the editor's cursor to
  // at least one highlighted region (`usePointClickSync.ts`, which highlights unconditionally —
  // see that hook's own doc), bring the *first* one's page into view. This is the toggle's entire
  // job; the highlight itself is always live regardless of `session.syncEnabled`. It is also load-
  // bearing beyond just scrolling: a page outside the viewport (+ overscan) is not mounted at all
  // (`visibleArtifactIndices` above), so without this effect a highlight on an off-screen page has
  // no DOM element to attach its `lf-preview-highlight` class to in the first place.
  // In single-page layout, following means turning the page, so it happens once per new highlight:
  // otherwise a page the user turned to by hand would be turned back at once.
  const followedRegions = useRef<unknown>(undefined);
  useEffect(() => {
    if (!session.syncEnabled) {
      followedRegions.current = undefined;
      return;
    }
    // The first region on a page that is shown: a build with `-dcrop` or `-dpreview` repeats the
    // source's anchors in files the preview leaves out, and lists those first.
    const targetArtifactIndex = highlightedRegions.find((region) =>
      svgArtifactIndices.includes(region['artifact-index']),
    )?.['artifact-index'];
    if (targetArtifactIndex === undefined) {
      return;
    }
    if (session.layoutMode === 'single') {
      if (followedRegions.current === highlightedRegions) {
        return;
      }
      followedRegions.current = highlightedRegions;
      const pageNumber = svgArtifactIndices.indexOf(targetArtifactIndex) + 1;
      if (pageNumber > 0) {
        // A turn to a different page is a jump back/forward crosses; `goToPage` records it, and
        // does nothing when the page is already the one shown.
        goToPage(pageNumber, svgArtifactIndices.length);
      }
      return;
    }
    followedRegions.current = undefined;
    const element = containerRef.current;
    const target = layouts.find((layout) => layout.artifactIndex === targetArtifactIndex);
    if (!element || !target) {
      return;
    }
    const alreadyVisible =
      target.top >= element.scrollTop &&
      target.top + target.height <= element.scrollTop + viewport.height;
    if (!alreadyVisible) {
      element.scrollTop = target.top;
    }
  }, [
    session.syncEnabled,
    session.layoutMode,
    highlightedRegions,
    layouts,
    svgArtifactIndices,
    viewport.height,
  ]);

  // Single-page layout shows one page at a time, so turning the page is this pane's own job: a new
  // page starts at its top, and the keys that would scroll past an edge turn to the neighbouring
  // page instead.
  useLayoutEffect(() => {
    const element = containerRef.current;
    if (element && session.layoutMode === 'single') {
      element.scrollTop = 0;
      element.scrollLeft = 0;
    }
  }, [singlePageIndex, session.layoutMode]);

  const handlePageKey = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      // Only keys aimed at the pane itself: a menu opened over the page handles its own.
      if (event.target !== event.currentTarget || event.altKey || event.ctrlKey || event.metaKey) {
        return;
      }
      const element = event.currentTarget;
      const atTop = element.scrollTop <= 0;
      const atBottom = element.scrollTop + element.clientHeight >= element.scrollHeight - 1;
      const atLeft = element.scrollLeft <= 0;
      const atRight = element.scrollLeft + element.clientWidth >= element.scrollWidth - 1;
      const page = singlePageIndex + 1;
      let next: number | undefined;
      if ((event.key === 'PageDown' && atBottom) || (event.key === 'ArrowRight' && atRight)) {
        next = page + 1;
      } else if ((event.key === 'PageUp' && atTop) || (event.key === 'ArrowLeft' && atLeft)) {
        next = page - 1;
      } else if (event.key === 'Home') {
        next = 1;
      } else if (event.key === 'End') {
        next = svgPages.length;
      }
      if (next === undefined) {
        return;
      }
      event.preventDefault();
      dismissHover();
      goToPage(next, svgPages.length);
    },
    [singlePageIndex, svgPages.length, dismissHover],
  );

  const handleAnchorClick = useCallback(
    (artifactIndex: number, elementIndex: number) => {
      if (!client || !lsp || !projectRoot) {
        return;
      }
      openRegionAtSource(
        client,
        lsp,
        projectRoot,
        buildId,
        { 'artifact-index': artifactIndex, 'element-index': elementIndex },
        groupId,
      ).catch((error: unknown) => {
        log.warn('preview-pages', 'click-to-source failed', error);
      });
    },
    [client, lsp, projectRoot, buildId, groupId],
  );

  const highlightsFor = useCallback(
    (artifactIndex: number): number[] =>
      highlightedRegions
        .filter((region) => region['artifact-index'] === artifactIndex)
        .map((region) => region['element-index']),
    [highlightedRegions],
  );

  if (session.layoutMode === 'single') {
    // All four already computed above, where the zoom-anchoring hooks need them too.
    const pageIndex = singlePageIndex;
    const current = singlePage;
    const currentWidth = singleWidth;
    const currentHeight = singleHeight;
    return (
      <div
        className="lf-preview-pages lf-preview-pages--single"
        ref={containerRef}
        onScroll={dismissHover}
        onKeyDown={handlePageKey}
        tabIndex={0}
        role="region"
        aria-label={t('preview.page.region')}
      >
        {current && (
          <div
            ref={contentRef}
            className="lf-preview-pages__single-page"
            style={{ width: currentWidth, height: currentHeight }}
          >
            <PreviewPage
              artifactHandle={current.artifact.id}
              artifactIndex={current.index}
              client={client}
              width={currentWidth}
              height={currentHeight}
              highlightedElementIndices={highlightsFor(current.index)}
              onMeasuredAspectRatio={handleMeasuredAspectRatio}
              onMeasuredViewBox={client ? handleMeasuredViewBox : undefined}
              onAnchorClick={handleAnchorClick}
              onContextMenu={openContextMenu}
              onHoverMove={handleHoverMove}
              onHoverEnd={dismissHover}
            />
            {client && (
              <GeometryOverlayLayer
                client={client}
                buildId={buildId}
                page={pageIndex + 1}
                width={currentWidth}
                height={currentHeight}
                viewBox={measuredViewBoxes[current.index]}
              />
            )}
            {hoveredBox && hover.artifactIndex === current.index && (
              <GrobHoverHighlight
                box={hoveredBox}
                width={currentWidth}
                height={currentHeight}
                viewBox={measuredViewBoxes[current.index]}
              />
            )}
          </div>
        )}
        <PreviewContextMenu
          target={contextTarget}
          page={contextPage}
          buildId={buildId}
          client={client}
          lsp={lsp}
          projectRoot={projectRoot}
          groupId={groupId}
          onClose={closeContextMenu}
        />
        <GrobHoverCard hover={hover} buildId={buildId} client={client} />
      </div>
    );
  }

  // `pinnedArtifactIndices` is non-empty only while a pinch gesture is in progress — see
  // `handleGestureStart` above for why a gesture must never unmount the page under the fingers.
  const visible = new Set([
    ...visibleArtifactIndices(layouts, scrollTop, viewport.height, OVERSCAN_PX),
    ...(pinnedArtifactIndices ?? []),
  ]);
  const visibleLayouts = layouts.filter((layout) => visible.has(layout.artifactIndex));

  return (
    <div
      className="lf-preview-pages"
      ref={containerRef}
      onScroll={handleScroll}
      tabIndex={0}
      role="region"
      aria-label={t('preview.page.region')}
    >
      <div
        ref={contentRef}
        className="lf-preview-pages__scroll-content"
        style={{ height: totalHeight(layouts), width: contentWidth }}
      >
        {visibleLayouts
          .map((layout) => {
            const artifact = artifactByIndex.get(layout.artifactIndex);
            if (!artifact) {
              return null;
            }
            const layoutWidth = widthFor(
              measuredAspectRatios[layout.artifactIndex] ?? PLACEHOLDER_ASPECT_RATIO,
            );
            // The same 1-based page numbering `handleScroll` above already computes for
            // `session.scrollPosition.page` — the Nth SVG artifact, in build-artifact order, is
            // page N (matching `groblens::svg::SvgIndex::build`'s own 1-based convention).
            const pageNumber = svgArtifactIndices.indexOf(layout.artifactIndex) + 1;
            return (
              <div
                key={layout.artifactIndex}
                data-artifact-index={layout.artifactIndex}
                className="lf-preview-pages__page-slot"
                style={{
                  transform: `translateY(${String(layout.top)}px)`,
                  width: layoutWidth,
                  height: layout.height,
                }}
              >
                <PreviewPage
                  artifactHandle={artifact.id}
                  artifactIndex={layout.artifactIndex}
                  client={client}
                  width={layoutWidth}
                  height={layout.height}
                  highlightedElementIndices={highlightsFor(layout.artifactIndex)}
                  onMeasuredAspectRatio={handleMeasuredAspectRatio}
                  onMeasuredViewBox={client ? handleMeasuredViewBox : undefined}
                  onAnchorClick={handleAnchorClick}
                  onContextMenu={openContextMenu}
                  onHoverMove={handleHoverMove}
                  onHoverEnd={dismissHover}
                />
                {client && (
                  <GeometryOverlayLayer
                    client={client}
                    buildId={buildId}
                    page={pageNumber}
                    width={layoutWidth}
                    height={layout.height}
                    viewBox={measuredViewBoxes[layout.artifactIndex]}
                  />
                )}
                {hoveredBox && hover.artifactIndex === layout.artifactIndex && (
                  <GrobHoverHighlight
                    box={hoveredBox}
                    width={layoutWidth}
                    height={layout.height}
                    viewBox={measuredViewBoxes[layout.artifactIndex]}
                  />
                )}
              </div>
            );
          })}
      </div>
      <PreviewContextMenu
        target={contextTarget}
        page={contextPage}
        buildId={buildId}
        client={client}
        lsp={lsp}
        projectRoot={projectRoot}
        groupId={groupId}
        onClose={closeContextMenu}
      />
      <GrobHoverCard hover={hover} buildId={buildId} client={client} />
    </div>
  );
}
