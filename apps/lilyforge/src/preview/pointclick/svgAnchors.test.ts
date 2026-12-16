// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import {
  anchorAtElementIndex,
  elementIndexOf,
  isTextEditAnchor,
  nearestTextEditAnchor,
  textEditAnchors,
} from './svgAnchors.js';

function svgRoot(markup: string): SVGSVGElement {
  const wrapper = document.createElement('div');
  wrapper.innerHTML = markup;
  const svg = wrapper.querySelector('svg');
  if (!svg) {
    throw new Error('fixture markup must contain an <svg> root');
  }
  return svg;
}

/** `querySelector`, but throws instead of returning `null` — every fixture below is hand-written
 * markup this test controls, so a missing match is a broken fixture, not a real "not found" case
 * a caller needs to branch on (`docs/CONVENTIONS.md`'s own non-null-assertion ban is why this
 * exists at all, rather than a bare `!`). */
function mustQuery(root: ParentNode, selector: string): Element {
  const found = root.querySelector(selector);
  if (!found) {
    throw new Error(`fixture is missing an element matching ${selector}`);
  }
  return found;
}

function mustQueryAll(root: ParentNode, selector: string): Element[] {
  return Array.from(root.querySelectorAll(selector));
}

function nth<T>(array: readonly T[], index: number): T {
  const value = array[index];
  if (value === undefined) {
    throw new Error(`expected an element at index ${String(index)}`);
  }
  return value;
}

const TWO_ANCHOR_SVG = `
  <svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">
    <a xlink:href="textedit:///scores/score.ly:1:0:1"><g class="notehead-a"><circle /></g></a>
    <a href="not-a-textedit-link"><g class="ignored"><rect /></g></a>
    <a xlink:href="textedit:///scores/score.ly:2:0:1"><g class="notehead-b"><rect /></g></a>
  </svg>
`;

describe('isTextEditAnchor', () => {
  it('accepts an <a> whose xlink:href starts with textedit:', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const anchor = mustQuery(root, 'a');
    expect(isTextEditAnchor(anchor)).toBe(true);
  });

  it('rejects an <a> with an unrelated href', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const anchors = mustQueryAll(root, 'a');
    expect(isTextEditAnchor(nth(anchors, 1))).toBe(false);
  });

  it('rejects a non-<a> element even if it somehow carries a textedit href attribute', () => {
    const root = svgRoot(
      '<svg xmlns="http://www.w3.org/2000/svg"><g href="textedit:///x.ly:1:0:1"></g></svg>',
    );
    const group = mustQuery(root, 'g');
    expect(isTextEditAnchor(group)).toBe(false);
  });
});

describe('textEditAnchors', () => {
  it('finds every textedit anchor in document order, skipping unrelated <a> elements', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const anchors = textEditAnchors(root);
    expect(anchors).toHaveLength(2);
    expect(nth(anchors, 0).querySelector('.notehead-a')).not.toBeNull();
    expect(nth(anchors, 1).querySelector('.notehead-b')).not.toBeNull();
  });
});

describe('nearestTextEditAnchor', () => {
  it('walks up from a deeply nested click target to its enclosing anchor', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const circle = mustQuery(root, 'circle');
    const anchor = nearestTextEditAnchor(circle, root);
    expect(anchor).not.toBeNull();
    expect(anchor?.querySelector('.notehead-a')).not.toBeNull();
  });

  it('returns null for a click with no enclosing textedit anchor at all', () => {
    const root = svgRoot('<svg xmlns="http://www.w3.org/2000/svg"><rect id="bg" /></svg>');
    const rect = mustQuery(root, '#bg');
    expect(nearestTextEditAnchor(rect, root)).toBeNull();
  });

  it('returns null rather than escaping past root into unrelated ancestor markup', () => {
    const wrapper = document.createElement('div');
    wrapper.innerHTML = `<a href="textedit:///outside.ly:1:0:1">${TWO_ANCHOR_SVG}</a>`;
    const svg = mustQuery(wrapper, 'svg');
    const rect = mustQuery(svg, 'rect');
    // The real enclosing textedit anchor for this click is *outside* `svg` (the wrapper's own
    // `<a>`) — `nearestTextEditAnchor` must not walk past `root` to find it, since a click inside
    // one page's inlined SVG must never resolve to a different page's (or the page host's own)
    // anchor.
    expect(nearestTextEditAnchor(rect, svg)).toBeNull();
  });
});

describe('elementIndexOf and anchorAtElementIndex round-trip', () => {
  it('agree with each other for every anchor in a real page', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const anchors = textEditAnchors(root);
    anchors.forEach((anchor, index) => {
      expect(elementIndexOf(anchor, root)).toBe(index);
      expect(anchorAtElementIndex(root, index)).toBe(anchor);
    });
  });

  it('elementIndexOf reports -1 for an anchor from a different document', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    const other = svgRoot(TWO_ANCHOR_SVG);
    const foreignAnchor = mustQuery(other, 'a');
    expect(elementIndexOf(foreignAnchor, root)).toBe(-1);
  });

  it('anchorAtElementIndex returns null past the end of the anchor list', () => {
    const root = svgRoot(TWO_ANCHOR_SVG);
    expect(anchorAtElementIndex(root, 99)).toBeNull();
  });
});
