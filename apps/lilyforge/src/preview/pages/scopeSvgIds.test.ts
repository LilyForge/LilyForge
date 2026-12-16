// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { scopeSvgIds } from './scopeSvgIds.js';

/** A page as LilyPond's cairo backend writes it: glyphs declared once, drawn by reference. */
function page(shape: string): string {
  return [
    '<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">',
    `<defs><g id="glyph-0-0"><path d="${shape}"/></g></defs>`,
    '<use xlink:href="#glyph-0-0" x="1" y="2"/>',
    '</svg>',
  ].join('');
}

/** What the browser does with a reference: the first element of that name in the document. */
function resolve(document: string, reference: string): string | undefined {
  const id = reference.replace(/^#/, '');
  return new RegExp(`id="${id}"><path d="([^"]*)"`).exec(document)?.[1];
}

describe('scopeSvgIds', () => {
  it('renames what a page declares and every reference to it', () => {
    const scoped = scopeSvgIds(page('M 1 1'), 'p1');
    expect(scoped).toContain('<g id="p1-glyph-0-0">');
    expect(scoped).toContain('<use xlink:href="#p1-glyph-0-0" x="1" y="2"/>');
    expect(scoped).not.toContain('"glyph-0-0"');
  });

  it('lets two pages that declare the same id each draw their own shape', () => {
    const first = scopeSvgIds(page('M 1 1'), 'p1');
    const second = scopeSvgIds(page('M 9 9'), 'p2');
    const document = first + second;
    expect(resolve(document, /xlink:href="(#p1-glyph-0-0)"/.exec(first)?.[1] ?? '')).toBe('M 1 1');
    expect(resolve(document, /xlink:href="(#p2-glyph-0-0)"/.exec(second)?.[1] ?? '')).toBe('M 9 9');
  });

  it('renames a plain href and url() references, quoted or not', () => {
    const svg = [
      '<svg><clipPath id="clip-1"><rect/></clipPath>',
      '<g clip-path="url(#clip-1)"/>',
      '<g style="clip-path: url(\'#clip-1\')"/>',
      '<g style="clip-path: url(&quot;#clip-1&quot;)"/>',
      '<use href="#clip-1"/></svg>',
    ].join('');
    const scoped = scopeSvgIds(svg, 'p3');
    expect(scoped.match(/p3-clip-1/g)).toHaveLength(5);
    expect(scoped).not.toMatch(/#clip-1/);
  });

  it('leaves alone a reference to something the page does not declare', () => {
    const svg = '<svg><g id="a"/><use href="#elsewhere"/><a xlink:href="textedit:///x.ly:1:2:3"/></svg>';
    expect(scopeSvgIds(svg, 'p')).toBe(
      '<svg><g id="p-a"/><use href="#elsewhere"/><a xlink:href="textedit:///x.ly:1:2:3"/></svg>',
    );
  });

  it('leaves attributes that only end in id alone', () => {
    const svg = '<svg><g data-id="a" xml:id="a" id="a"/></svg>';
    expect(scopeSvgIds(svg, 'p')).toBe('<svg><g data-id="a" xml:id="a" id="p-a"/></svg>');
  });

  it('returns a page with no ids as it was', () => {
    const svg = '<svg><text font-family="serif">a</text></svg>';
    expect(scopeSvgIds(svg, 'p')).toBe(svg);
  });
});
