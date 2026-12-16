// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What a right-click on a rendered page names: the anchor it landed in (if any) and the point it
 * landed at. Both are *identifications*, computed the only two ways this application is allowed
 * to compute them — `pointclick/svgAnchors.ts`'s structural, index-based anchor walk, and
 * `svgUserPoint.ts`'s browser-performed client→user-unit transform. Neither is resolved here into
 * a source position or a grob: that is `pointclick/at-region`'s and `grob/hit-test`'s job
 * respectively, and this module never pre-empts either.
 *
 * Kept apart from `PreviewPage.tsx` so the "what did the pointer name" question is testable
 * without rendering a page, and so `PreviewPage` keeps exactly one line of context-menu code.
 */

import { elementIndexOf, nearestTextEditAnchor } from '../pointclick/svgAnchors.js';
import { svgUserPointAt, type SvgUserPoint } from './svgUserPoint.js';

export interface PreviewContextTarget {
  /** Which page, as its position in the build's own *unfiltered* artifact list — the same
   * `artifact-index` an `SvgRegionDto` carries (`pointclick/svgAnchors.ts`'s own doc). */
  artifactIndex: number;
  /** The `element-index` of the `textedit:` anchor the pointer landed inside, or `null` for a
   * click on page background or on a grob `lilybuild` never attributed a position to — the
   * ordinary, documented "unattributed" case, not a failure. */
  elementIndex: number | null;
  /** Where the pointer landed, in this page's SVG user units, or `null` when the browser could
   * not answer (`svgUserPoint.ts`). */
  point: SvgUserPoint | null;
  /** Where to open the menu, in client coordinates. */
  clientX: number;
  clientY: number;
}

/** What a context-menu press on `root` named. `origin` is the event's own target element — the
 * glyph actually pressed, rarely the enclosing `<a>` itself. */
export function previewContextTargetAt(
  root: SVGSVGElement,
  artifactIndex: number,
  origin: Element,
  clientX: number,
  clientY: number,
): PreviewContextTarget {
  const anchor = nearestTextEditAnchor(origin, root);
  const elementIndex = anchor ? elementIndexOf(anchor, root) : -1;
  return {
    artifactIndex,
    elementIndex: elementIndex >= 0 ? elementIndex : null,
    point: svgUserPointAt(root, clientX, clientY),
    clientX,
    clientY,
  };
}
