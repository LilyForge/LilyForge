// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Ranking for Quick Open: "fuzzy, **recent** and **path** matching", in one order.
 *
 * # Why this is a module and not four lines inside the dialog
 *
 * The three kinds of matching the design names interact, and the interaction is the whole behaviour:
 * typing `cel` should put `parts/cello.ly` above `misc/celesta-notes.ily` because the *file name*
 * matched rather than only the directory, and should put either above both if the user opened it
 * ten seconds ago. That is a scoring decision with edge cases, so it is a pure function with tests
 * rather than a `useMemo` nobody can exercise.
 *
 * # The frontend only orders
 *
 * The scoping note: "Frontend fuzzy scoring may order already-returned candidates; symbol
 * discovery/semantics remain in Rust/LSP." Every candidate here came from `project/list-files` or
 * `workspace/symbol`. Nothing in this file discovers anything.
 */

import fuzzysort from 'fuzzysort';

/** The least a match may score and still be shown. `fuzzysort`'s own default is `0.5`, which is
 * tuned for command names; a path query like `pa/ce` legitimately scores lower against
 * `parts/cello.ly` because so much of the target is unmatched, and dropping it would make path
 * matching — one of the three kinds the design names — not work. */
const THRESHOLD = 0.1;

/** How many results the list shows. Enough to scroll, few enough that the first keystroke of a
 * three-letter query does not rank ten thousand files. */
const LIMIT = 50;

/** Added to a candidate's score when it is in the recent list, scaled by how recent it is. Small
 * enough that a strong name match still beats a weak recent one — recency breaks ties and lifts
 * near-equals, it does not override what the user typed. */
const RECENT_BONUS = 0.15;

export interface QuickOpenItem {
  /** The absolute path, which is what opening it needs. */
  path: string;
  /** The path relative to the project root — what the user reads, and what path matching runs
   * against. */
  relativePath: string;
  /** The last segment, matched separately so a name match outranks a directory match. */
  name: string;
}

/** Split `path` into the shape {@link rankQuickOpen} ranks. `root` may be `undefined` before a
 * project is open, in which case the whole path is its own relative form. */
export function quickOpenItem(path: string, root: string | undefined): QuickOpenItem {
  const prefix = root ? `${root.replace(/\/+$/, '')}/` : '';
  const relativePath = prefix && path.startsWith(prefix) ? path.slice(prefix.length) : path;
  const name = relativePath.split('/').pop() ?? relativePath;
  return { path, relativePath, name };
}

/**
 * Order `items` for `query`.
 *
 * An empty query is the *recent* list, most recently opened first, followed by everything else in
 * the order it arrived — which is what makes Quick Open with no typing a usable "go back to what I
 * was working on" list rather than an alphabetical directory dump.
 *
 * @param recent absolute paths, most recently opened first.
 */
export function rankQuickOpen(
  query: string,
  items: readonly QuickOpenItem[],
  recent: readonly string[],
): QuickOpenItem[] {
  if (query.trim() === '') {
    const byPath = new Map(items.map((item) => [item.path, item]));
    const recentItems = recent
      .map((path) => byPath.get(path))
      .filter((item): item is QuickOpenItem => item !== undefined);
    const seen = new Set(recentItems.map((item) => item.path));
    return [...recentItems, ...items.filter((item) => !seen.has(item.path))].slice(0, LIMIT);
  }

  const rank = new Map(recent.map((path, index) => [path, 1 - index / recent.length]));
  return fuzzysort
    .go(query, items, {
      // `name` first so that, all else equal, a hit in the file name outranks one in a directory
      // that happens to contain the same letters.
      keys: ['name', 'relativePath'],
      threshold: THRESHOLD,
      limit: LIMIT,
      scoreFn: (result) => {
        const name = result[0]?.score ?? 0;
        const path = result[1]?.score ?? 0;
        const base = Math.max(name, path * 0.9);
        return base + RECENT_BONUS * (rank.get(result.obj.path) ?? 0);
      },
    })
    .map((result) => result.obj);
}
