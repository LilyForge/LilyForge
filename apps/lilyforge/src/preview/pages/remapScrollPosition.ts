// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The incremental-update remapping: after a rebuild produces a new set of page artifacts for
 * the same target, keep the user's scroll position and zoom level rather than resetting to the
 * top. Zoom needs no remapping at all — it is a client-side number that has nothing to do with
 * page count and simply carries over unchanged. Scroll position does, because the *number* of
 * pages can itself change (an edit that adds or removes a page break), and "page 40 of 60" is not
 * the same position as "page 40 of 61".
 *
 * This is deliberately presentation-level approximation, not a claim about where the user's edit
 * actually landed: the preview asks for exactly that, "state precisely
 * what 'preserving position' means when the page count itself changes" — see
 * {@link remapScrollPosition}'s own doc for the precise statement.
 */

export interface ScrollPosition {
  /** 1-based page number. */
  page: number;
  /** How far scrolled through that page, 0 (top) to 1 (bottom) — the "relative scroll offset
   * within a page" the design names. */
  fraction: number;
}

function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/**
 * Remap `previous` from a build with `previousPageCount` pages to one with `newPageCount` pages.
 *
 * **When the page count is unchanged** (by far the common case — most edits do not shift
 * pagination at all): the exact same page and fraction carry over untouched. This is not an
 * approximation; a rebuild that reflows to the identical number of pages really did leave the
 * user's position where it was.
 *
 * **When the page count changes**: there is no way to know, from page count alone, which new page
 * corresponds to the content the user was looking at — an edit near the top of the score can
 * reflow every page after it, so "page 40" of a 61-page result is not necessarily anything like
 * "page 40" of the previous 60-page one. What this function actually does is preserve the user's
 * **proportional depth through the whole document** (`(page - 1 + fraction) / pageCount`,
 * unchanged across the remap) — the same fraction of the way through the score, not the same page
 * number. This is an honest, stated approximation: "roughly where you were, scaled to the new
 * length," not "the same music," which is the most a presentation-level remap can promise without
 * `lilybuild` telling it anything about *what* changed.
 */
export function remapScrollPosition(
  previous: ScrollPosition,
  previousPageCount: number,
  newPageCount: number,
): ScrollPosition {
  if (newPageCount <= 0) {
    return { page: 1, fraction: 0 };
  }
  if (previousPageCount <= 0 || previousPageCount === newPageCount) {
    return {
      page: clamp(Math.round(previous.page), 1, newPageCount),
      fraction: clamp(previous.fraction, 0, 1),
    };
  }

  const previousDepth = (clamp(previous.page, 1, previousPageCount) - 1 + clamp(previous.fraction, 0, 1)) / previousPageCount;
  const newDepth = previousDepth * newPageCount;
  const page = clamp(Math.floor(newDepth) + 1, 1, newPageCount);
  const fraction = clamp(newDepth - Math.floor(newDepth), 0, 1);
  return { page, fraction };
}
