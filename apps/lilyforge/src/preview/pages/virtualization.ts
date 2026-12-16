// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Pure layout arithmetic behind the multi-page virtualised renderer. Deliberately not
 * `react-aria-components`' `Virtualizer`/`ListLayout` (the primitive `design-system/primitives/
 * Tree.tsx`/`Table.tsx` already use): `ListLayout`
 * assumes a fixed or precomputable row height decided once, up front, but a page's rendered
 * height here depends on live zoom and fit-mode state the user changes continuously during a
 * gesture — recomputing `ListLayout`'s own row-height table on every zoom tick is not what that
 * primitive is built for, and would fight its own caching rather than use it. A dedicated,
 * hand-written windowing approach — this module — fits the actual shape of the problem instead.
 *
 * Every function here is plain arithmetic over numbers already known (an estimated or measured
 * page height in CSS pixels, a scroll offset, a viewport height) — never SVG geometry, never a
 * `transform` or `textedit:` string. This is exactly the "presentation, not domain logic"
 * distinction `docs/adr/0004-logic-in-rust.md` draws: computing where a placeholder rectangle
 * goes on screen from numbers the user's own scroll gesture produced is display, not a decision
 * about the score itself.
 */

/** LilyPond's default paper size, A4 portrait (the preview's own
 * discussion of `ArtifactHandleDto` carrying no recorded width/height): a placeholder's aspect
 * ratio before any page has actually been fetched and measured once. Deliberately just a guess —
 * see {@link PageSizing}'s own doc for the tradeoff this represents. */
export const PLACEHOLDER_ASPECT_RATIO = 210 / 297;

/** One page's layout within the continuous-scroll container: which artifact index it is (a
 * position within the build's own, unfiltered `BuildOutcomeDto.artifacts` — see `pointclick/
 * svgAnchors.ts`'s own doc for why that specific index matters), and where it sits vertically. */
export interface PageLayout {
  artifactIndex: number;
  top: number;
  height: number;
}

/** How tall to draw a page. `measuredAspectRatio` (width / height) is present once a page has
 * been fetched and its real SVG root measured at least once this session; before that, every page
 * falls back to {@link PLACEHOLDER_ASPECT_RATIO} — an honest guess, not a claim about the real
 * page, which is exactly why the design calls the not-yet-fetched state a "placeholder" rather than a
 * skeleton of the real content. */
export function pageHeight(containerWidth: number, aspectRatio: number): number {
  if (containerWidth <= 0 || aspectRatio <= 0) {
    return 0;
  }
  return containerWidth / aspectRatio;
}

/** Lay out every page in the continuous-scroll container, top to bottom, from a per-page height
 * list already computed by {@link pageHeight} (or a real measurement) for each one. */
export function layoutPages(artifactIndices: readonly number[], heights: readonly number[]): PageLayout[] {
  let top = 0;
  const layouts: PageLayout[] = [];
  for (const [index, artifactIndex] of artifactIndices.entries()) {
    const height = heights[index] ?? 0;
    layouts.push({ artifactIndex, top, height });
    top += height;
  }
  return layouts;
}

/** The total scrollable height of the continuous-scroll container — what its outer, relatively
 * positioned wrapper's `height` style is set to, so the scrollbar's own proportions stay correct
 * even though most pages are not actually mounted. */
export function totalHeight(layouts: readonly PageLayout[]): number {
  const last = layouts[layouts.length - 1];
  return last ? last.top + last.height : 0;
}

/** Which pages are within `overscanPx` of the current viewport — the only ones actually mounted
 * (the "a 200-page score does not mount 200 full-resolution SVGs at once"). Returns
 * `PageLayout.artifactIndex` values, in the same top-to-bottom order `layouts` was given in. */
export function visibleArtifactIndices(
  layouts: readonly PageLayout[],
  scrollTop: number,
  viewportHeight: number,
  overscanPx: number,
): number[] {
  const top = scrollTop - overscanPx;
  const bottom = scrollTop + viewportHeight + overscanPx;
  return layouts
    .filter((layout) => layout.top + layout.height >= top && layout.top <= bottom)
    .map((layout) => layout.artifactIndex);
}

/** The page whose vertical span contains `scrollTop` (or the nearest one, if `scrollTop` is past
 * the last page) — "which page is the user looking at right now", used both to report the current
 * page number in the UI and as the anchor for {@link module:remapScrollPosition}'s own "page
 * number" half. */
export function pageAtScrollTop(layouts: readonly PageLayout[], scrollTop: number): PageLayout | undefined {
  if (layouts.length === 0) {
    return undefined;
  }
  const found = layouts.find((layout) => scrollTop < layout.top + layout.height);
  return found ?? layouts[layouts.length - 1];
}
