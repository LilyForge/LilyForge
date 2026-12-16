// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import {
  PLACEHOLDER_ASPECT_RATIO,
  layoutPages,
  pageAtScrollTop,
  pageHeight,
  totalHeight,
  visibleArtifactIndices,
} from './virtualization.js';

describe('pageHeight', () => {
  it('scales with container width for a fixed aspect ratio', () => {
    expect(pageHeight(1000, PLACEHOLDER_ASPECT_RATIO)).toBeCloseTo(1000 / (210 / 297), 5);
  });

  it('is zero for a degenerate container width or aspect ratio', () => {
    expect(pageHeight(0, PLACEHOLDER_ASPECT_RATIO)).toBe(0);
    expect(pageHeight(1000, 0)).toBe(0);
    expect(pageHeight(1000, -1)).toBe(0);
  });
});

describe('layoutPages and totalHeight', () => {
  it('stacks pages top to bottom with no gaps or overlaps', () => {
    const layouts = layoutPages([0, 1, 2], [100, 200, 150]);
    expect(layouts).toEqual([
      { artifactIndex: 0, top: 0, height: 100 },
      { artifactIndex: 1, top: 100, height: 200 },
      { artifactIndex: 2, top: 300, height: 150 },
    ]);
    expect(totalHeight(layouts)).toBe(450);
  });

  it('preserves the given artifact index even when pages are not contiguous (a non-svg artifact interleaved)', () => {
    // `artifactIndex` is a position within the build's own *unfiltered* `outcome.artifacts` — see
    // `pointclick/svgAnchors.ts`'s doc for why this must never be re-derived from a filtered,
    // svg-only list's own position.
    const layouts = layoutPages([0, 2, 5], [100, 100, 100]);
    expect(layouts.map((layout) => layout.artifactIndex)).toEqual([0, 2, 5]);
  });

  it('totalHeight of an empty layout is zero', () => {
    expect(totalHeight([])).toBe(0);
  });
});

describe('visibleArtifactIndices at scale (a synthetic 100-page fixture)', () => {
  const PAGE_HEIGHT = 1000;
  const PAGE_COUNT = 100;
  const layouts = layoutPages(
    Array.from({ length: PAGE_COUNT }, (_, index) => index),
    Array.from({ length: PAGE_COUNT }, () => PAGE_HEIGHT),
  );

  it('mounts only the pages within the viewport plus overscan, never all 100', () => {
    // Scrolled to roughly the middle of the document, a modest viewport and overscan.
    const scrollTop = 50 * PAGE_HEIGHT;
    const visible = visibleArtifactIndices(layouts, scrollTop, 800, 500);
    expect(visible.length).toBeLessThan(10);
    expect(visible).toEqual(visible.slice().sort((a, b) => a - b));
    for (const index of visible) {
      expect(index).toBeGreaterThanOrEqual(48);
      expect(index).toBeLessThanOrEqual(52);
    }
  });

  it('the first page is visible at the very top of the document', () => {
    const visible = visibleArtifactIndices(layouts, 0, 800, 200);
    expect(visible).toContain(0);
  });

  it('the last page is visible at the very bottom of the document', () => {
    const scrollTop = totalHeight(layouts) - 800;
    const visible = visibleArtifactIndices(layouts, scrollTop, 800, 200);
    expect(visible).toContain(PAGE_COUNT - 1);
  });

  it('an empty layout has no visible pages', () => {
    expect(visibleArtifactIndices([], 0, 800, 200)).toEqual([]);
  });
});

describe('pageAtScrollTop', () => {
  const layouts = layoutPages([0, 1, 2], [100, 200, 150]);

  it('finds the page containing a scroll position in its interior', () => {
    expect(pageAtScrollTop(layouts, 50)?.artifactIndex).toBe(0);
    expect(pageAtScrollTop(layouts, 150)?.artifactIndex).toBe(1);
    expect(pageAtScrollTop(layouts, 320)?.artifactIndex).toBe(2);
  });

  it('clamps to the last page when scrolled past the end', () => {
    expect(pageAtScrollTop(layouts, 10_000)?.artifactIndex).toBe(2);
  });

  it('returns undefined for an empty layout', () => {
    expect(pageAtScrollTop([], 0)).toBeUndefined();
  });
});
