// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Zoom-invariant scroll anchoring: keep one spot in the document under one spot on the screen
 * while the zoom (and therefore the whole page layout) changes underneath it.
 *
 * This is a direct port of the pair qpageview — the page-view library Frescobaldi's own score
 * preview is built on — uses for exactly this: `PageLayout.pos2offset` / `PageLayout.offset2pos`
 * (`qpageview/layout.py`), driven by `View.keepCentered` (`qpageview/view.py`), which every one of
 * its zoom paths goes through (pinch gesture, ctrl+wheel, zoom in/out buttons, fit-width/
 * fit-page, rotation). Frescobaldi's pinch handler itself contains no anchoring arithmetic at all
 * — it just calls `setZoomFactor(startFactor * totalScaleFactor, hotSpot)`, and this is where the
 * "the pinched point stays put" behaviour actually lives.
 *
 * # Why an *anchor*, and not a pixel delta
 *
 * The obvious formula — "the content scaled by `ratio`, so shift scroll by `point * (ratio - 1)`"
 * — is correct only when the layout change really is one uniform scaling of one rigid box. This
 * renderer's is not: pages are laid out one after another from per-page heights that come from
 * aspect ratios measured asynchronously (`virtualization.ts`), the container carries fixed,
 * *non*-scaling padding, pages are centred horizontally within a content box whose own width only
 * grows once a page is wider than the viewport, and `fitMode: 'page'` sizes each page from its own
 * aspect ratio rather than from a common factor. Every one of those breaks the rigid-box premise,
 * and each one has to be compensated for by hand, correctly, or the anchor drifts.
 *
 * qpageview's answer is to never express the anchor in pixels in the first place. A position is
 * stored as a *page index plus a fraction of that page's own width and height* — a coordinate that
 * is by construction independent of zoom, of page sizes, of padding and of centring, because all
 * of those live in the conversion, not in the stored value. Convert to it before the layout
 * changes, convert back after, and the difference between where the anchor now is and where it
 * should be is the scroll correction. Nothing has to know *why* the layout changed.
 */

import type { PageLayout } from './virtualization.js';

/** One page's rendered box, in CSS pixels relative to the scrollable content element's own
 * top-left corner — qpageview's `page.pos()`/`page.width`/`page.height` (`qpageview/page.py`).
 * Deliberately the *content* element's corner and not the scroll container's: the container's own
 * padding does not scale with zoom, and measuring from inside it cancels that out by construction
 * rather than by a correction term that has to be kept in step with the CSS. */
export interface PageBox {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** The scrollable content element's own size, in CSS pixels — the fallback frame of reference for
 * a position that belongs to no page at all (an empty document), matching qpageview's own
 * `self.width`/`self.height` branch in `pos2offset`. */
export interface ContentSize {
  width: number;
  height: number;
}

/** A position in the document that means the same thing at every zoom level: qpageview's
 * `(index, x, y)` offset tuple. `page` indexes the {@link PageBox} list it was taken against, or
 * is `-1` for "no page" (an empty document), in which case `x`/`y` are fractions of the whole
 * content box instead. `x`/`y` are fractions of that page's own width and height — normally in
 * `0..1`, but deliberately not clamped: a point in the gap between two pages, or beside a page,
 * is a real position the user can pinch on, and it round-trips correctly precisely because it is
 * allowed to fall outside its page. */
export interface ZoomAnchor {
  page: number;
  x: number;
  y: number;
}

/** The page whose vertical band contains `y`, else the vertically nearest one — qpageview's
 * `pageAt(pos) or nearestPageAt(pos)`. Vertical containment alone is the meaningful test for a
 * continuous, one-page-per-row layout: a point horizontally beside a page (in the margin the
 * container's own background paints) still belongs to that page's row, which is exactly what the
 * user sees it as. */
function pageIndexAt(boxes: readonly PageBox[], y: number): number {
  let nearest = -1;
  let nearestDistance = Number.POSITIVE_INFINITY;
  for (const [index, box] of boxes.entries()) {
    if (y >= box.top && y < box.top + box.height) {
      return index;
    }
    const distance = y < box.top ? box.top - y : y - (box.top + box.height);
    if (distance < nearestDistance) {
      nearestDistance = distance;
      nearest = index;
    }
  }
  return nearest;
}

/** Convert a point in content coordinates into the zoom-invariant anchor for that same spot —
 * qpageview's `pos2offset`. Call this *before* changing the zoom. */
export function anchorAt(
  boxes: readonly PageBox[],
  content: ContentSize,
  point: { x: number; y: number },
): ZoomAnchor {
  const page = pageIndexAt(boxes, point.y);
  const box = boxes[page];
  if (!box || box.width <= 0 || box.height <= 0) {
    return {
      page: -1,
      x: content.width > 0 ? point.x / content.width : 0,
      y: content.height > 0 ? point.y / content.height : 0,
    };
  }
  return {
    page,
    x: (point.x - box.left) / box.width,
    y: (point.y - box.top) / box.height,
  };
}

/** Convert an anchor back into a point in content coordinates — qpageview's `offset2pos`. Call
 * this *after* the new layout has landed, against that new layout's own boxes. */
export function pointOf(
  boxes: readonly PageBox[],
  content: ContentSize,
  anchor: ZoomAnchor,
): { x: number; y: number } {
  const box = boxes[anchor.page];
  if (!box) {
    return { x: anchor.x * content.width, y: anchor.y * content.height };
  }
  return { x: box.left + anchor.x * box.width, y: box.top + anchor.y * box.height };
}

/** Build the {@link PageBox} list for the continuous-scroll layout from what `virtualization.ts`
 * already computes (each page's vertical position and height) plus each page's rendered width.
 *
 * The horizontal `left` mirrors `.lf-preview-pages__page-slot`'s own CSS centring (`left: 50%;
 * translate: -50%` within a content box of `contentWidth`) rather than assuming pages start at the
 * content box's left edge — a page narrower than the content box really is drawn centred, and an
 * anchor that ignored that would drift horizontally by half the difference on every zoom step. */
export function pageBoxes(
  layouts: readonly PageLayout[],
  widths: readonly number[],
  contentWidth: number,
): PageBox[] {
  return layouts.map((layout, index) => {
    const width = widths[index] ?? 0;
    return {
      left: Math.max(0, (contentWidth - width) / 2),
      top: layout.top,
      width,
      height: layout.height,
    };
  });
}
