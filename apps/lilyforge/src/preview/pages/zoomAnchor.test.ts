// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { anchorAt, pageBoxes, pointOf, type PageBox } from './zoomAnchor.js';

/** Three A4-ish pages stacked continuously in a content box wide enough that each one is centred
 * — the shape `PreviewPages.tsx` actually produces below `fitMode: 'width'`. */
function boxesAt(zoom: number, contentWidth = 800): PageBox[] {
  const width = 600 * zoom;
  const height = 850 * zoom;
  return [0, 1, 2].map((index) => ({
    left: Math.max(0, (Math.max(contentWidth, width) - width) / 2),
    top: index * height,
    width,
    height,
  }));
}

function contentOf(boxes: readonly PageBox[], contentWidth = 800): { width: number; height: number } {
  const last = boxes[boxes.length - 1];
  return {
    width: Math.max(contentWidth, boxes[0]?.width ?? 0),
    height: last ? last.top + last.height : 0,
  };
}

describe('anchorAt / pointOf (qpageview pos2offset / offset2pos)', () => {
  it('round-trips a point unchanged when the layout does not change', () => {
    const boxes = boxesAt(1);
    const content = contentOf(boxes);
    const point = { x: 340, y: 1200 };
    expect(pointOf(boxes, content, anchorAt(boxes, content, point))).toEqual(point);
  });

  it('follows the same spot on the same page when every page is scaled', () => {
    const before = boxesAt(1);
    const after = boxesAt(2);
    // Halfway across the second page, a quarter of the way down it.
    const anchor = anchorAt(before, contentOf(before), { x: 100 + 300, y: 850 + 212.5 });
    expect(anchor.page).toBe(1);
    expect(anchor.x).toBeCloseTo(0.5, 10);
    expect(anchor.y).toBeCloseTo(0.25, 10);

    const point = pointOf(after, contentOf(after), anchor);
    const box = after[1];
    expect(box).toBeDefined();
    expect(point.x).toBeCloseTo((box?.left ?? 0) + (box?.width ?? 0) * 0.5, 10);
    expect(point.y).toBeCloseTo((box?.top ?? 0) + (box?.height ?? 0) * 0.25, 10);
  });

  it('is unaffected by a page becoming wider than the content box (centring turning off)', () => {
    // At zoom 1 the 600px page is centred in an 800px content box (left: 100); at zoom 2 the
    // 1200px page is wider than it, so the content box grows and the page sits at left: 0. A
    // pixel-delta correction has to know about that switch; the anchor does not.
    const before = boxesAt(1);
    const after = boxesAt(2);
    expect(before[0]?.left).toBe(100);
    expect(after[0]?.left).toBe(0);

    const anchor = anchorAt(before, contentOf(before), { x: 100, y: 0 }); // the page's own left edge
    expect(anchor.x).toBeCloseTo(0, 10);
    expect(pointOf(after, contentOf(after), anchor).x).toBeCloseTo(0, 10);
  });

  it('keeps a point below the last page anchored to that page rather than to nothing', () => {
    const before = boxesAt(1);
    const anchor = anchorAt(before, contentOf(before), { x: 400, y: 3000 });
    expect(anchor.page).toBe(2);
    expect(anchor.y).toBeGreaterThan(1);
    // Deliberately not clamped: it round-trips exactly because it is allowed past the page's end.
    expect(pointOf(before, contentOf(before), anchor).y).toBeCloseTo(3000, 10);
  });

  it('falls back to whole-content fractions when there are no pages at all', () => {
    const content = { width: 800, height: 600 };
    const anchor = anchorAt([], content, { x: 400, y: 300 });
    expect(anchor).toEqual({ page: -1, x: 0.5, y: 0.5 });
    expect(pointOf([], content, anchor)).toEqual({ x: 400, y: 300 });
  });

  it('treats a zero-sized page as no page rather than dividing by zero', () => {
    const boxes: PageBox[] = [{ left: 0, top: 0, width: 0, height: 0 }];
    const anchor = anchorAt(boxes, { width: 800, height: 600 }, { x: 400, y: 300 });
    expect(anchor.page).toBe(-1);
    expect(Number.isFinite(anchor.x)).toBe(true);
    expect(Number.isFinite(anchor.y)).toBe(true);
  });
});

describe('pageBoxes', () => {
  it('centres each page within the content box, as the page-slot CSS does', () => {
    const layouts = [
      { artifactIndex: 0, top: 0, height: 850 },
      { artifactIndex: 1, top: 850, height: 850 },
    ];
    expect(pageBoxes(layouts, [600, 600], 800)).toEqual([
      { left: 100, top: 0, width: 600, height: 850 },
      { left: 100, top: 850, width: 600, height: 850 },
    ]);
  });

  it('never pushes a page wider than the content box off to a negative left', () => {
    const layouts = [{ artifactIndex: 0, top: 0, height: 1700 }];
    expect(pageBoxes(layouts, [1200], 800)[0]?.left).toBe(0);
  });

  it('treats a page with no known width as zero-width rather than NaN', () => {
    const layouts = [{ artifactIndex: 0, top: 0, height: 850 }];
    expect(pageBoxes(layouts, [], 800)[0]).toEqual({ left: 400, top: 0, width: 0, height: 850 });
  });
});
