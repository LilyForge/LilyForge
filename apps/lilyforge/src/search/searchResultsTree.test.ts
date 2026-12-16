// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { WorkspaceSearchMatch } from '../editor/lsp/LspClient.js';
import { buildResultsTree } from './searchResultsTree.js';

const range = { start: { line: 3, character: 2 }, end: { line: 3, character: 8 } };

describe('buildResultsTree', () => {
  it('is empty for no matches', () => {
    expect(buildResultsTree([])).toEqual([]);
  });

  it('groups matches by file, with a 1-based line:column label per match', () => {
    const matches: WorkspaceSearchMatch[] = [
      { uri: 'file:///proj/score.ly', range, lineText: '  melody = { c4 }' },
      { uri: 'file:///proj/part.ily', range, lineText: 'harmony' },
      { uri: 'file:///proj/score.ly', range, lineText: '  melody again' },
    ];

    const tree = buildResultsTree(matches);
    expect(tree.map((node) => node.label)).toEqual(['score.ly (2)', 'part.ily (1)']);
    expect(tree[0]?.children?.map((child) => child.label)).toEqual([
      '4:3  melody = { c4 }',
      '4:3  melody again',
    ]);
  });

  it('decodes a percent-encoded file name for the group label', () => {
    const matches: WorkspaceSearchMatch[] = [
      { uri: 'file:///proj/my%20score.ly', range, lineText: 'x' },
    ];
    expect(buildResultsTree(matches)[0]?.label).toBe('my score.ly (1)');
  });
});
