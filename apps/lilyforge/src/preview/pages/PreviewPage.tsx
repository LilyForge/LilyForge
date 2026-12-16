// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One mounted page: fetches its SVG text, inlines it, and wires point-and-click on top of the
 * real, rendered DOM it produces.
 *
 * # Why `dangerouslySetInnerHTML` is safe here
 *
 * The SVG comes from a build artifact this session itself produced, by spawning LilyPond as a
 * local child process against the user's own open project (`lilybuild::process`) — never fetched
 * from a network origin or pasted in by a third party. `docs/NON-GOALS.md` §7 and this whole
 * application's CSP already forbid remote content entirely; the artifact this component renders
 * is, structurally, the same trust category as a file the user's own editor already has open,
 * not third-party markup. It is inlined (rather than shown in an `<img>`/`<iframe>`) specifically
 * *because* point-and-click and highlighting need its real DOM elements to exist, per the design.
 *
 * # Why reading the SVG root's own `width`/`height`/`viewBox` is not the geometry this work bans
 *
 * The preview's NFR forbids computing a coordinate, transform, or position
 * from raw SVG/geometry data — deciding *where something is* in the score. Reading the SVG
 * document's own outer intrinsic size to answer "how tall should this page's placeholder be" is
 * the ordinary presentation question every `<img>`/`<video>` element on the web answers via
 * `naturalWidth`/`naturalHeight`; it never looks inside the document at a note, a `transform`, or
 * an `xlink:href`. See `pages/virtualization.ts`'s own doc for why an aspect ratio is needed at
 * all before a page is virtualised.
 */

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { BridgeClient } from '../../bridge/client.js';
import { fetchArtifactText } from '../artifacts/fetchArtifact.js';
import { withScoreFonts } from '../fonts/scoreFonts.js';
import { scopeSvgIds } from './scopeSvgIds.js';
import { beginPerformanceMeasurement, markPerformance } from '../../performance.js';
import { nearestTextEditAnchor, elementIndexOf, textEditAnchors } from '../pointclick/svgAnchors.js';
import {
  previewContextTargetAt,
  type PreviewContextTarget,
} from '../contextmenu/previewContextTarget.js';
import type { GrobHoverTarget } from '../hover/useGrobHover.js';
import { log } from '../../log.js';
import './PreviewPage.css';

/** Hands each loaded page an id prefix of its own, for the life of the document: a rebuilt page gets
 * a new one, so the old and the new never share an id while one replaces the other. */
let nextIdScope = 0;

type LoadState =
  | { status: 'loading' }
  | { status: 'loaded'; svg: string }
  | { status: 'unavailable' };

export interface PreviewPageProps {
  artifactHandle: string;
  artifactIndex: number;
  client: BridgeClient | undefined;
  /** The page's rendered size, in CSS pixels — computed by `PreviewPages.tsx` from the current
   * zoom/fit-mode state and (once measured) this page's own aspect ratio. Applied as a plain
   * `width`/`height` on this page's wrapper, letting the browser scale the inlined, unmodified SVG
   * to fill it (`PreviewPage.css`'s `width: 100%; height: 100%` on the SVG root) — vector output
   * scales losslessly this way, and no `transform: scale(...)` bookkeeping is needed on top of it
   * (ADR-0007: "vector rendering scales cleanly to any zoom level"). */
  width: number;
  height: number;
  /** Which `element-index`es within this page should carry the point-and-click highlight right
   * now (the one-to-many case: every one of them, not just the first). */
  highlightedElementIndices: readonly number[];
  onMeasuredAspectRatio: (artifactIndex: number, aspectRatio: number) => void;
  /** The SVG root's own intrinsic `viewBox` — the same
   * presentation measurement `onMeasuredAspectRatio` already reports, just the absolute box rather
   * than the ratio, so `overlay/GeometryOverlayLayer.tsx` can size its own `<svg viewBox>` to align
   * pixel-for-pixel with this page's real coordinate space instead of recomputing one. Optional:
   * only the overlay-hosting caller needs it. */
  onMeasuredViewBox?: (artifactIndex: number, viewBox: { width: number; height: number }) => void;
  onAnchorClick: (artifactIndex: number, elementIndex: number) => void;
   /** A context-menu press anywhere on this page — reported for page background too, not only for an anchored glyph: `grob/hit-test`
   * answers for a point, and plenty of grobs carry no `textedit:` anchor of their own. */
  onContextMenu?: (target: PreviewContextTarget) => void;
  /** Every mouse move over this page (`hover/useGrobHover.ts`), with the SVG root the point
   * belongs to. */
  onHoverMove?: (target: GrobHoverTarget) => void;
  /** The pointer left this page, pressed a button, or is not a mouse at all. */
  onHoverEnd?: () => void;
}

export function PreviewPage({
  artifactHandle,
  artifactIndex,
  client,
  width,
  height,
  highlightedElementIndices,
  onMeasuredAspectRatio,
  onMeasuredViewBox,
  onAnchorClick,
  onContextMenu,
  onHoverMove,
  onHoverEnd,
}: PreviewPageProps): React.JSX.Element {
  const { t } = useTranslation();
  // Keyed by `artifactHandle` rather than reset with a synchronous `setState` at the top of the
  // fetch effect below (which `eslint-plugin-react-hooks`' `set-state-in-effect` rule flags as a
  // cascading-render hazard): `state` derives "loading" whenever the last *completed* fetch was
  // for a different handle than the one currently requested, so a handle change (a rebuild
  // producing a new artifact for the same page) is picked up without an extra render-then-reset
  // step.
  const [loaded, setLoaded] = useState<{ handle: string; state: LoadState } | null>(null);
  // `useMemo`, not a plain `const`: a fresh `{ status: 'loading' }` object literal on every render
  // while still loading would give the two effects below (which depend on `state`) a new
  // reference each time, re-running them every render rather than only when the load actually
  // finishes — the exact "wrap the initialisation in its own useMemo" fix
  // `eslint-plugin-react-hooks`'s `exhaustive-deps` rule asks for here.
  const state: LoadState = useMemo(
    () => (loaded?.handle === artifactHandle ? loaded.state : { status: 'loading' }),
    [loaded, artifactHandle],
  );
  const containerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let cancelled = false;
    const finishFetch = beginPerformanceMeasurement(
      artifactIndex === 0 ? 'preview-first-page-fetch' : 'preview-visible-page-fetch',
    );
    fetchArtifactText(artifactHandle, client)
      .then(async (result) => {
        finishFetch();
        // Before the page mounts, so its text is never drawn in a substitute first.
        const fonted = await withScoreFonts(result.text, client);
        if (!cancelled) {
          nextIdScope += 1;
          const svg = scopeSvgIds(fonted, `lf-page-${String(nextIdScope)}`);
          setLoaded({ handle: artifactHandle, state: { status: 'loaded', svg } });
        }
      })
      .catch((error: unknown) => {
        finishFetch();
        if (!cancelled) {
          log.warn('preview-page', `artifact ${artifactHandle} is unavailable`, error);
          setLoaded({ handle: artifactHandle, state: { status: 'unavailable' } });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [artifactHandle, artifactIndex, client]);

  // Measure the fetched SVG's own intrinsic aspect ratio exactly once per load, from its root
  // element's own `viewBox`/`width`/`height` — see this file's own doc for why this is a
  // presentation measurement, not the geometry computation the NFR forbids.
  useEffect(() => {
    if (state.status !== 'loaded') {
      return;
    }
    const root = containerRef.current?.querySelector('svg');
    if (!root) {
      return;
    }
    if (artifactIndex === 0) {
      markPerformance('preview-first-page-mounted');
    }
    const viewBox = root.viewBox.baseVal;
    const svgWidth = viewBox.width > 0 ? viewBox.width : Number.parseFloat(root.getAttribute('width') ?? '0');
    const svgHeight = viewBox.height > 0 ? viewBox.height : Number.parseFloat(root.getAttribute('height') ?? '0');
    if (svgWidth > 0 && svgHeight > 0) {
      onMeasuredAspectRatio(artifactIndex, svgWidth / svgHeight);
      onMeasuredViewBox?.(artifactIndex, { width: svgWidth, height: svgHeight });
    }
  }, [state, artifactIndex, onMeasuredAspectRatio, onMeasuredViewBox]);

  // Apply the highlight class to exactly the anchors named by `highlightedElementIndices` —
  // presentation styling of an already-identified element, as designed: "the frontend's
  // highlight rendering targets the identified DOM element directly ... which is itself
  // presentation, not a recomputation of its position."
  useEffect(() => {
    if (state.status !== 'loaded') {
      return;
    }
    const root = containerRef.current?.querySelector('svg');
    if (!root) {
      return;
    }
    const anchors = textEditAnchors(root);
    for (const [index, anchor] of anchors.entries()) {
      anchor.classList.toggle('lf-preview-highlight', highlightedElementIndices.includes(index));
    }
  }, [state, highlightedElementIndices]);

  const handleClick = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      const root = containerRef.current?.querySelector('svg');
      if (!root || !(event.target instanceof Element)) {
        return;
      }
      // No link in a score is ever followed: a score can carry one to any web site, and following
      // it would replace the whole application with that site.
      if (event.target.closest('a')) {
        event.preventDefault();
      }
      const anchor = nearestTextEditAnchor(event.target, root);
      // Only the primary button asks for the source.
      if (!anchor || event.button !== 0) {
        return;
      }
      // `anchor`'s `href` is a `textedit:` URI with no protocol handler, so the click's default
      // action is a real navigation attempt this app never wants to happen — proven observable
      // and destructive, not merely theoretical: on real hosted Linux/WebKitGTK it tore down the entire rendered app, leaving an empty document with no
      // tabs and no preview, while Chromium/WKWebView happened to swallow the same navigation
      // silently. Relying on that engine difference was never correct; every legitimate reason to
      // reach this branch is to translate the click into an app-level position sync instead of
      // letting the browser navigate, the same reasoning `handleContextMenu` below already
      // documents for its own default action.
      const elementIndex = elementIndexOf(anchor, root);
      if (elementIndex >= 0) {
        onAnchorClick(artifactIndex, elementIndex);
      }
    },
    [artifactIndex, onAnchorClick],
  );

  const handleContextMenu = useCallback(
    (event: React.MouseEvent<HTMLDivElement>) => {
      const root = containerRef.current?.querySelector('svg');
      if (!onContextMenu || !root || !(event.target instanceof Element)) {
        return;
      }
      // The webview's own menu offers nothing meaningful over a rendered score (it is not a text
      // document and has no navigable links), and would cover this one.
      event.preventDefault();
      onContextMenu(
        previewContextTargetAt(root, artifactIndex, event.target, event.clientX, event.clientY),
      );
    },
    [artifactIndex, onContextMenu],
  );

  const handlePointerMove = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      // A drag, or a pen or finger, has no "resting on" a grob to report.
      if (event.pointerType !== 'mouse' || event.buttons !== 0) {
        onHoverEnd?.();
        return;
      }
      const root = containerRef.current?.querySelector('svg');
      if (!onHoverMove || !root) {
        return;
      }
      onHoverMove({ artifactIndex, root, clientX: event.clientX, clientY: event.clientY });
    },
    [artifactIndex, onHoverMove, onHoverEnd],
  );

  const sizeStyle = { width: `${String(width)}px`, height: `${String(height)}px` };

  // A stable object identity, not a fresh `{ __html: ... }` literal per render. React 19 re-applies
  // `dangerouslySetInnerHTML` whenever the prop *object* differs — not whenever its `__html` string
  // does — so a literal here re-parses and replaces this page's entire `<svg>` subtree on every
  // single render of this component. Measured directly, with a `MutationObserver` on this element:
  // one `childList` mutation (one node removed, one added) per unrelated re-render.
  //
  // Three things break when it does. WebKit dispatches every event of a trackpad gesture to the
  // node it hit-tested at `gesturestart`, so a pinch over the score died the instant anything
  // re-rendered — which is what made the live, per-tick zoom in `pages/PreviewPages.tsx` look
  // impossible on this engine. The highlight classes the effect above applies are silently wiped,
  // since that effect only re-runs when the *load state* changes, not on every render. And every
  // scroll tick re-parses and re-rasterises every mounted page's SVG, which is precisely the kind
  // of work the performance budget exists to remove.
  const svgHtml = useMemo(
    () => ({ __html: state.status === 'loaded' ? state.svg : '' }),
    [state],
  );

  if (state.status === 'loading') {
    return <div className="lf-preview-page lf-preview-page--loading" style={sizeStyle} />;
  }
  if (state.status === 'unavailable') {
    return (
      <div className="lf-preview-page lf-preview-page--unavailable" style={sizeStyle}>
        {t('preview.unavailable')}
      </div>
    );
  }

  return (
    <div
      ref={containerRef}
      className="lf-preview-page"
      style={sizeStyle}
      onClick={handleClick}
      onAuxClick={handleClick}
      onContextMenu={handleContextMenu}
      onPointerMove={handlePointerMove}
      onPointerLeave={onHoverEnd}
      onPointerDown={onHoverEnd}
      dangerouslySetInnerHTML={svgHtml}
    />
  );
}
