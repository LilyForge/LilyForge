// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Structural, index-based identification of a rendered `textedit:` anchor within one inlined SVG
 * page — the frontend half of the preview's "verify the actual
 * identification mechanism `lilybuild` built and project it": `lilybuild::pointclick::SvgRegion`
 * identifies a region by two plain indices (which artifact, which anchor in document order), so
 * the frontend's own job is to compute the *same* `element_index` for a clicked anchor by
 * counting its position among every `textedit:` anchor in the same SVG root, in document order —
 * exactly the order `lilybuild::pointclick::textedit_hrefs` scans the underlying SVG text in.
 *
 * # What this file deliberately does not do
 *
 * The preview's NFR: "no coordinate, transform, or position is computed in
 * TypeScript from raw SVG/geometry data." Every function below either (a) walks the DOM tree
 * structurally (`parentElement`, `querySelectorAll`, array position) or (b) checks whether an
 * attribute's value *starts with* the literal string `textedit:`, for element identification
 * only. Nothing here reads what a `textedit:` URI's `FILE`/`LINE`/`CHAR`/`COLUMN` fields say,
 * decodes its percent-encoding, or inspects a `transform` attribute at all — that is entirely
 * `lilybuild::pointclick`'s job, already done once, in Rust, before this SVG ever reached the
 * browser. `apps/lilyforge/eslint.config.js`'s `no-restricted-syntax` rules for `src/preview/**`
 * mechanically enforce this same boundary — see that file's own comment for exactly what they
 * catch and why a bare `startsWith('textedit:')` prefix check is deliberately still allowed.
 */

/** The XML namespace `xlink:href` lives in on real LilyPond SVG output (`docs/adr/
 * 0007-svg-primary-backend.md`; `scm/lily/output-svg.scm`'s own anchor emission). Plain `href` is
 * checked first: modern SVG (and every browser's own DOM) accepts the un-namespaced attribute
 * too, so both are read the same structural way a browser already resolves them. */
const XLINK_NAMESPACE = 'http://www.w3.org/1999/xlink';

const TEXTEDIT_PREFIX = 'textedit:';

/** The literal `href`/`xlink:href` attribute *value* of `element`, or `null` if it has neither —
 * reading an attribute's value is not "parsing" it; nothing here inspects the string beyond the
 * prefix check `isTextEditAnchor` performs immediately below. */
function hrefOf(element: Element): string | null {
  return element.getAttribute('href') ?? element.getAttributeNS(XLINK_NAMESPACE, 'href');
}

/** Whether `element` is an `<a>` whose href *starts with* `textedit:` — a prefix check for
 * element identification, the one exception the preview's NFR names
 * explicitly. Never decodes, splits or otherwise reads what follows the prefix. */
export function isTextEditAnchor(element: Element): boolean {
  if (element.tagName.toLowerCase() !== 'a') {
    return false;
  }
  return hrefOf(element)?.startsWith(TEXTEDIT_PREFIX) ?? false;
}

/** Every `textedit:` anchor within `root`, in document order — the same order
 * `lilybuild::pointclick::SourceMap::build`'s own `textedit_hrefs` enumerates them in, so a
 * position computed here agrees with `SvgRegion.element_index` by construction (both are "how
 * many such anchors came before this one, scanning the same document the same way"). */
export function textEditAnchors(root: Element): Element[] {
  return Array.from(root.querySelectorAll('a')).filter(isTextEditAnchor);
}

/** Walk up from `start` to the nearest ancestor `<a>` (inclusive of `start` itself) that is a
 * `textedit:` anchor, stopping at `root` — the click-handling half of the "click → source": a
 * click inside a notehead's grouped `<g>` must still resolve to the enclosing anchor, since the
 * click target is rarely the `<a>` element itself. `null` if no such ancestor exists before
 * `root` (a click on page background, or on a grob `lilybuild` never attributed a position to —
 * `lilybuild::pointclick`'s own module doc, "what an unattributed grob looks like in practice"). */
export function nearestTextEditAnchor(start: Element, root: Element): Element | null {
  let node: Element | null = start;
  while (node !== null) {
    if (isTextEditAnchor(node)) {
      return node;
    }
    if (node === root) {
      return null;
    }
    node = node.parentElement;
  }
  return null;
}

/** `anchor`'s position among every `textedit:` anchor in `root`, in document order — the
 * `element-index` half of an `SvgRegionDto`. `-1` if `anchor` is not a `textedit:` anchor within
 * `root` at all (should not happen for an `anchor` obtained from `nearestTextEditAnchor` against
 * the same `root`, but a caller that got one from elsewhere gets an honest "not found" rather than
 * a wrong index). */
export function elementIndexOf(anchor: Element, root: Element): number {
  return textEditAnchors(root).indexOf(anchor);
}

/** The `element-index`'th `textedit:` anchor within `root`, in document order — the reverse of
 * {@link elementIndexOf}, used to apply a highlight to the anchor a `pointclick/at-source` result
 * named by index (the "source → highlight"). `null` if `root` has fewer such anchors than
 * `elementIndex` requires (the SVG changed since the index was computed, or the index refers to a
 * different artifact's page than `root` renders). */
export function anchorAtElementIndex(root: Element, elementIndex: number): Element | null {
  return textEditAnchors(root)[elementIndex] ?? null;
}
