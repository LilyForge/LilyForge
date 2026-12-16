// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type * as lsp from 'vscode-languageserver-protocol';
import type { projectIncludeGraph } from '@lilyforge/lilybridge-client';

import {
  buildIncludeTree,
  buildOutlineTree,
  containingChain,
  parseStructureId,
} from './structureTrees.js';

const t = (key: string): string => key;

function range(startLine: number, endLine: number): lsp.Range {
  return { start: { line: startLine, character: 0 }, end: { line: endLine, character: 0 } };
}

function symbol(
  name: string,
  kind: number,
  lines: [number, number],
  children?: lsp.DocumentSymbol[],
): lsp.DocumentSymbol {
  return {
    name,
    kind: kind as lsp.SymbolKind,
    range: range(lines[0], lines[1]),
    selectionRange: range(lines[0], lines[0]),
    children,
  };
}

function node(
  overrides: Partial<projectIncludeGraph.IncludeNodeDto> & { path: string },
): projectIncludeGraph.IncludeNodeDto {
  return {
    spelling: null,
    from: null,
    site: null,
    confident: true,
    status: 'resolved',
    searched: [],
    includes: [],
    ...overrides,
  };
}

describe('buildOutlineTree', () => {
  it("keeps the server's nesting and encodes each row's destination in its id", () => {
    const nodes = buildOutlineTree([
      symbol('melody', 13, [1, 1]),
      symbol('\\book', 2, [2, 9], [symbol('\\score', 5, [3, 8])]),
    ]);
    expect(nodes.map((it) => it.label)).toEqual(['melody', '\\book']);
    expect(nodes[0]?.id).toBe('outline:1:0');
    const score = nodes[1]?.children?.[0];
    expect(score?.label).toBe('\\score');
    expect(parseStructureId(score?.id ?? '')).toEqual({
      kind: 'position',
      line: 3,
      character: 0,
    });
  });

  it("shows a context's type beside its name", () => {
    const [row] = buildOutlineTree([
      { ...symbol('upper', 3, [1, 4]), detail: 'Staff' },
    ]);
    expect(row?.label).toBe('upper · Staff');
  });

  it("gives a leaf no children rather than an empty array, so it does not render a chevron", () => {
    expect(buildOutlineTree([symbol('melody', 13, [1, 1])])[0]?.children).toBeUndefined();
  });
});

describe('buildIncludeTree', () => {
  it('nests the tree and navigates to the include site in the including file', () => {
    const tree = buildIncludeTree(
      node({
        path: 'score.ly',
        includes: [
          node({
            path: 'parts.ily',
            spelling: 'parts.ily',
            from: 'score.ly',
            site: { start: { line: 4, character: 9 }, end: { line: 4, character: 20 } },
          }),
        ],
      }),
      t,
    );
    expect(tree.label).toBe('score.ly');
    const child = tree.children?.[0];
    expect(child?.label).toBe('parts.ily');
    // Pressing the row goes to the `\include` in `score.ly`, not to the top of `parts.ily`.
    expect(parseStructureId(child?.id ?? '')).toEqual({
      kind: 'file',
      path: 'score.ly',
      line: 4,
      character: 9,
    });
  });

  it('marks an unresolved include, a cycle, a repeat and a system include visibly', () => {
    const tree = buildIncludeTree(
      node({
        path: 'score.ly',
        includes: [
          node({ path: 'missing.ily', status: 'unresolved', searched: ['/a', '/b'] }),
          node({ path: 'score.ly', status: 'cycle' }),
          node({ path: 'shared.ily', status: 'repeated' }),
          node({ path: '/usr/share/lilypond/ly/init.ly', status: 'system' }),
        ],
      }),
      t,
    );
    expect(tree.children?.map((it) => it.label)).toEqual([
      'missing.ily · navigation.include.unresolved',
      'score.ly · navigation.include.cycle',
      'shared.ily · navigation.include.repeated',
      '/usr/share/lilypond/ly/init.ly · navigation.include.system',
    ]);
    expect(tree.children?.map((it) => it.icon)).toEqual([
      'include-unresolved',
      'include-cycle',
      'include',
      'file-text',
    ]);
  });

  it('gives two rows for the same file distinct ids, so the tree can render both', () => {
    const tree = buildIncludeTree(
      node({
        path: 'score.ly',
        includes: [
          node({ path: 'shared.ily', from: 'score.ly' }),
          node({ path: 'shared.ily', from: 'score.ly', status: 'repeated' }),
        ],
      }),
      t,
    );
    const [first, second] = tree.children ?? [];
    expect(first?.id).not.toBe(second?.id);
  });
});

describe('parseStructureId', () => {
  it("rejects anything it did not write", () => {
    expect(parseStructureId('nonsense')).toBeNull();
    expect(parseStructureId('outline:x:0')).toBeNull();
  });

  it('keeps a path containing a colon intact', () => {
    expect(parseStructureId('include:2:3:/0/1|odd:name.ily')).toEqual({
      kind: 'file',
      path: 'odd:name.ily',
      line: 2,
      character: 3,
    });
  });
});

describe('containingChain', () => {
  const outline = [
    symbol('\\book', 2, [0, 20], [
      symbol('\\score', 5, [2, 18], [symbol('upper', 3, [4, 10])]),
    ]),
  ];

  it('returns the chain from outermost to innermost', () => {
    expect(containingChain(outline, { line: 5, character: 0 }).map((it) => it.name)).toEqual([
      '\\book',
      '\\score',
      'upper',
    ]);
  });

  it('stops at the innermost symbol that actually contains the position', () => {
    expect(containingChain(outline, { line: 15, character: 0 }).map((it) => it.name)).toEqual([
      '\\book',
      '\\score',
    ]);
  });

  it('is empty outside everything', () => {
    expect(containingChain(outline, { line: 40, character: 0 })).toEqual([]);
  });
});
