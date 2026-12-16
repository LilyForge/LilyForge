// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { previewContextTargetAt } from './previewContextTarget.js';

function svgRoot(markup: string): SVGSVGElement {
  const wrapper = document.createElement('div');
  wrapper.innerHTML = markup;
  const svg = wrapper.querySelector('svg');
  if (!svg) {
    throw new Error('fixture markup must contain an <svg> root');
  }
  return svg;
}

/** `querySelector`, but throws instead of returning `null` — the same fixture discipline
 * `pointclick/svgAnchors.test.ts` established, for the same reason. */
function mustQuery(root: ParentNode, selector: string): Element {
  const found = root.querySelector(selector);
  if (!found) {
    throw new Error(`fixture is missing an element matching ${selector}`);
  }
  return found;
}

const PAGE = `
  <svg>
    <a xlink:href="textedit:///score.ly:1:0:0"><g id="first"><rect id="glyph" /></g></a>
    <g id="unanchored"><rect id="barline" /></g>
    <a xlink:href="textedit:///score.ly:2:4:4"><g id="second"></g></a>
  </svg>
`;

describe('previewContextTargetAt', () => {
  it('names the anchor the press landed inside, by its document-order index', () => {
    const root = svgRoot(PAGE);
    const target = previewContextTargetAt(root, 3, mustQuery(root, '#glyph'), 120, 90);

    expect(target).toMatchObject({ artifactIndex: 3, elementIndex: 0, clientX: 120, clientY: 90 });
  });

  it('reports no anchor for a press on an unattributed grob, rather than the nearest one', () => {
    const root = svgRoot(PAGE);
    const target = previewContextTargetAt(root, 0, mustQuery(root, '#barline'), 5, 5);

    expect(target.elementIndex).toBeNull();
  });

  it('carries no point where the platform cannot map one, and still names the anchor', () => {
    // jsdom implements no screen CTM at all — the same degraded case a not-yet-rendered page
    // hits in a real browser (`svgUserPoint.ts`). The menu opens either way.
    const root = svgRoot(PAGE);
    const target = previewContextTargetAt(root, 0, mustQuery(root, '#second'), 5, 5);

    expect(target.point).toBeNull();
    expect(target.elementIndex).toBe(1);
  });
});
