// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { quickOpenItem, rankQuickOpen } from './quickOpen.js';

const ROOT = '/home/user/piece';

function items(...paths: string[]) {
  return paths.map((path) => quickOpenItem(`${ROOT}/${path}`, ROOT));
}

describe('quickOpenItem', () => {
  it('splits a path into the relative path and the file name', () => {
    const item = quickOpenItem('/home/user/piece/parts/cello.ly', ROOT);
    expect(item.relativePath).toBe('parts/cello.ly');
    expect(item.name).toBe('cello.ly');
  });

  it('leaves a path outside the root alone', () => {
    const item = quickOpenItem('/elsewhere/scratch.ly', ROOT);
    expect(item.relativePath).toBe('/elsewhere/scratch.ly');
    expect(item.name).toBe('scratch.ly');
  });

  it('treats a trailing slash on the root as the same root', () => {
    expect(quickOpenItem('/r/a.ly', '/r/').relativePath).toBe('a.ly');
  });
});

describe('rankQuickOpen', () => {
  it('shows recent files first when nothing is typed', () => {
    const all = items('score.ly', 'parts/cello.ly', 'parts/viola.ly');
    const ranked = rankQuickOpen('', all, [`${ROOT}/parts/viola.ly`]);
    expect(ranked.map((item) => item.relativePath)).toEqual([
      'parts/viola.ly',
      'score.ly',
      'parts/cello.ly',
    ]);
  });

  it('ignores a recent path that is no longer in the project', () => {
    const all = items('score.ly');
    const ranked = rankQuickOpen('', all, [`${ROOT}/deleted.ly`]);
    expect(ranked.map((item) => item.relativePath)).toEqual(['score.ly']);
  });

  it('matches on the file name', () => {
    const all = items('score.ly', 'parts/cello.ly');
    expect(rankQuickOpen('cello', all, [])[0]?.relativePath).toBe('parts/cello.ly');
  });

  it('matches on the path, not only the file name', () => {
    const all = items('score.ly', 'parts/cello.ly', 'notes/readme.md');
    const ranked = rankQuickOpen('parts', all, []);
    expect(ranked.map((item) => item.relativePath)).toContain('parts/cello.ly');
    expect(ranked.map((item) => item.relativePath)).not.toContain('notes/readme.md');
  });

  it('ranks a name match above a directory-only match', () => {
    // Both contain the letters of `cel`; only one is a *file* called that.
    const all = items('cello-parts/notes.ily', 'parts/cello.ly');
    expect(rankQuickOpen('cello', all, [])[0]?.relativePath).toBe('parts/cello.ly');
  });

  it('breaks a tie in favour of the more recently opened file', () => {
    const all = items('a/piece.ly', 'b/piece.ly');
    const first = rankQuickOpen('piece', all, [`${ROOT}/b/piece.ly`]);
    expect(first[0]?.relativePath).toBe('b/piece.ly');
    const second = rankQuickOpen('piece', all, [`${ROOT}/a/piece.ly`]);
    expect(second[0]?.relativePath).toBe('a/piece.ly');
  });

  it('does not let recency override what the user typed', () => {
    const all = items('parts/cello.ly', 'unrelated.ily');
    // `unrelated.ily` is the most recent file and still must not win a query it does not match.
    expect(rankQuickOpen('cello', all, [`${ROOT}/unrelated.ily`])[0]?.relativePath).toBe(
      'parts/cello.ly',
    );
  });

  it('returns nothing for a query nothing matches', () => {
    expect(rankQuickOpen('zzzz', items('score.ly'), [])).toEqual([]);
  });
});
