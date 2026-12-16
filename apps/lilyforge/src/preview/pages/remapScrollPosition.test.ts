// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { remapScrollPosition } from './remapScrollPosition.js';

describe('remapScrollPosition', () => {
  it('leaves position unchanged when the page count does not change (the common case)', () => {
    // "Rebuilding while scrolled to page 40 at 150% zoom returns the user
    // to page 40 ... not the top of page 1." Zoom itself is not this function's concern (a plain
    // client number carried over unchanged by the caller); this proves the page/fraction half.
    const result = remapScrollPosition({ page: 40, fraction: 0.37 }, 60, 60);
    expect(result).toEqual({ page: 40, fraction: 0.37 });
  });

  it('scales proportionally when the score gained a page', () => {
    // Depth through the old, 60-page document: (40 - 1 + 0.5) / 60.
    const result = remapScrollPosition({ page: 40, fraction: 0.5 }, 60, 61);
    const expectedDepth = (39.5 / 60) * 61;
    expect(result.page).toBe(Math.floor(expectedDepth) + 1);
    expect(result.fraction).toBeCloseTo(expectedDepth - Math.floor(expectedDepth), 5);
  });

  it('scales proportionally when the score lost pages', () => {
    const result = remapScrollPosition({ page: 40, fraction: 0.5 }, 60, 30);
    // Roughly halfway through 60 pages should land roughly halfway through 30.
    expect(result.page).toBeGreaterThanOrEqual(19);
    expect(result.page).toBeLessThanOrEqual(21);
  });

  it('the first page maps to the first page regardless of how much the page count changed', () => {
    const result = remapScrollPosition({ page: 1, fraction: 0 }, 60, 200);
    expect(result.page).toBe(1);
    expect(result.fraction).toBeCloseTo(0, 5);
  });

  it('the very end of the document maps to the very end of the new one', () => {
    const result = remapScrollPosition({ page: 60, fraction: 0.999 }, 60, 12);
    expect(result.page).toBe(12);
  });

  it('clamps a page number outside the previous document (a stale or corrupt position)', () => {
    const result = remapScrollPosition({ page: 999, fraction: 0.5 }, 60, 60);
    expect(result.page).toBe(60);
  });

  it('degrades to the top of page 1 when the new build has no pages at all', () => {
    const result = remapScrollPosition({ page: 40, fraction: 0.5 }, 60, 0);
    expect(result).toEqual({ page: 1, fraction: 0 });
  });

  it('treats an unknown previous page count (a first-ever preview) as "no remap possible", clamped to the new range', () => {
    const result = remapScrollPosition({ page: 1, fraction: 0 }, 0, 10);
    expect(result.page).toBe(1);
  });
});
