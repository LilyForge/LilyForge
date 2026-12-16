// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Keeping one page's `id`s from being read as another's.
 *
 * Every page is inlined into the same document, and an `id` there names one element for the whole
 * document, however many pages declare it. LilyPond's cairo backend draws each letter as a
 * reference to a glyph (`<use xlink:href="#glyph-0-1">`) and numbers the glyphs of a page from
 * zero, so each page declares `glyph-0-0`, `glyph-0-1` and so on, all of them with different shapes.
 * The browser resolves a reference to the first element of that name anywhere in the document, and
 * a page's text came out as another page's letters.
 *
 * So each page's ids, and the references to them, are renamed under a prefix of that page's own, in
 * the inlined markup only; the build's file is never changed.
 */

/** A `name="value"` attribute that declares an id: preceded by whitespace, so `data-id` and
 * `xml:id` are left alone. */
const ID_ATTRIBUTE = /(\sid=")([^"]*)(")/g;

/** An attribute that points at an element by fragment: `href="#a"` and `xlink:href="#a"`. */
const HREF_ATTRIBUTE = /(\s(?:xlink:)?href=")#([^"]*)(")/g;

/** A functional reference in a presentation attribute or a `style`: `url(#a)`, `url('#a')`. */
const URL_REFERENCE = /(url\(\s*(?:&quot;|&apos;|["'])?)#([^)"'&\s]+)/g;

export function scopeSvgIds(svg: string, scope: string): string {
  const declared = new Set<string>();
  for (const match of svg.matchAll(ID_ATTRIBUTE)) {
    declared.add(match[2] ?? '');
  }
  if (declared.size === 0) {
    return svg;
  }
  const renamed = (id: string): string => (declared.has(id) ? `${scope}-${id}` : id);
  return svg
    .replace(ID_ATTRIBUTE, (_match, open: string, id: string, close: string) =>
      `${open}${renamed(id)}${close}`,
    )
    .replace(HREF_ATTRIBUTE, (_match, open: string, id: string, close: string) =>
      `${open}#${renamed(id)}${close}`,
    )
    .replace(URL_REFERENCE, (_match, open: string, id: string) => `${open}#${renamed(id)}`);
}
