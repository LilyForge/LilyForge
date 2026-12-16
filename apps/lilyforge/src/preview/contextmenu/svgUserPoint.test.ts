// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { svgUserPointAt } from './svgUserPoint.js';

/** jsdom implements neither `getScreenCTM` nor `createSVGPoint`, and no `DOMMatrix`/`SVGPoint`
 * either — so these tests stand a real `SVGSVGElement` in for one whose two methods answer the
 * way a rendered page's would: a CTM that scales user units up by 2 and offsets the box by
 * (10, 20) on screen. That is exactly the pair of browser calls this module delegates to, and
 * the only behaviour it has of its own is delegating to them (and declining when it cannot). */
function svgWithScreenCtm(scale: number, offsetX: number, offsetY: number): SVGSVGElement {
  const root = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const inverse = {
    a: 1 / scale,
    d: 1 / scale,
    e: -offsetX / scale,
    f: -offsetY / scale,
  };
  Reflect.set(root, 'getScreenCTM', () => ({ inverse: () => inverse }));
  Reflect.set(root, 'createSVGPoint', () => ({
    x: 0,
    y: 0,
    matrixTransform(matrix: typeof inverse) {
      return { x: this.x * matrix.a + matrix.e, y: this.y * matrix.d + matrix.f };
    },
  }));
  return root;
}

describe('svgUserPointAt', () => {
  it('returns the point the browser’s own screen CTM maps the client coordinates to', () => {
    const root = svgWithScreenCtm(2, 10, 20);
    expect(svgUserPointAt(root, 30, 60)).toEqual({ x: 10, y: 20 });
  });

  it('declines when the element is not rendered and has no screen CTM', () => {
    const root = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    Reflect.set(root, 'getScreenCTM', () => null);
    Reflect.set(root, 'createSVGPoint', () => ({ x: 0, y: 0 }));
    expect(svgUserPointAt(root, 1, 1)).toBeNull();
  });

  it('declines, rather than throwing, where the platform implements neither method', () => {
    const root = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
    expect(svgUserPointAt(root, 1, 1)).toBeNull();
  });
});
