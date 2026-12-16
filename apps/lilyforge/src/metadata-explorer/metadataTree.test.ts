// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { projectMetadataResult } from '@lilyforge/lilybridge-client';
import { buildStructureTree, buildContextTree } from './metadataTree.js';

function field(name: string, value: string): projectMetadataResult.HeaderFieldDto {
  return { name, value };
}

describe('buildStructureTree', () => {
  it('is empty for a metadata document with nothing in it', () => {
    const metadata: projectMetadataResult.ProjectMetadataDto = {
      'file-assignments': [],
      books: [],
      'top-level-scores': [],
    };
    expect(buildStructureTree(metadata)).toEqual([]);
  });

  it('lists file-level fields, books (with header/paper/layout/bookparts/scores) and top-level scores', () => {
    const metadata: projectMetadataResult.ProjectMetadataDto = {
      'file-assignments': [field('title', '"Top"')],
      books: [
        {
          header: [field('title', '"Book"')],
          paper: [],
          layout: [],
          'book-parts': [
            {
              header: [],
              paper: [],
              layout: [],
              scores: [{ header: [], paper: [], layout: [field('indent', '0')] }],
            },
          ],
          scores: [],
        },
      ],
      'top-level-scores': [{ header: [], paper: [], layout: [] }],
    };

    const tree = buildStructureTree(metadata);
    expect(tree.map((node) => node.label)).toEqual(['\\header / top-level fields', '\\book', '\\score']);

    const book = tree[1];
    expect(book?.children?.map((child) => child.label)).toEqual(['\\header', '\\bookpart']);

    const bookPart = book?.children?.[1];
    expect(bookPart?.children?.map((child) => child.label)).toEqual(['\\score']);

    const nestedScore = bookPart?.children?.[0];
    expect(nestedScore?.children?.map((child) => child.label)).toEqual(['\\layout']);
  });

  it('omits an empty header/paper/layout block rather than showing an empty section', () => {
    const metadata: projectMetadataResult.ProjectMetadataDto = {
      'file-assignments': [],
      books: [{ header: [], paper: [], layout: [], 'book-parts': [], scores: [] }],
      'top-level-scores': [],
    };
    const tree = buildStructureTree(metadata);
    expect(tree[0]?.children).toEqual([]);
  });
});

describe('buildContextTree', () => {
  const location = (line: number, character: number): projectMetadataResult.ContextNodeDto['location'] => ({
    uri: 'file:///score.ly',
    range: { start: { line, character }, end: { line, character: character + 5 } },
  });

  it('is empty for no nodes', () => {
    expect(buildContextTree([])).toEqual([]);
  });

  it('nests children under their declared parent, preserving root order', () => {
    const nodes: projectMetadataResult.ContextNodeDto[] = [
      { 'context-type': 'Staff', name: null, location: location(3, 2), parent: null, nesting: { kind: 'no-parent-to-check' } },
      { 'context-type': 'Voice', name: null, location: location(4, 4), parent: 0, nesting: { kind: 'accepted' } },
    ];
    const tree = buildContextTree(nodes);
    expect(tree).toHaveLength(1);
    expect(tree[0]?.label).toContain('Staff');
    expect(tree[0]?.label).toContain('4:3');
    expect(tree[0]?.children).toHaveLength(1);
    expect(tree[0]?.children?.[0]?.label).toContain('Voice');
  });

  it('renders an unrecognised context type and a named context', () => {
    const nodes: projectMetadataResult.ContextNodeDto[] = [
      {
        'context-type': null,
        name: 'up',
        location: location(0, 0),
        parent: null,
        nesting: { kind: 'unknown-context-type', context_type: 'Mystery' },
      },
    ];
    const tree = buildContextTree(nodes);
    expect(tree[0]?.label).toContain('(unrecognised)');
    expect(tree[0]?.label).toContain('"up"');
    expect(tree[0]?.label).toContain('unknown context type: Mystery');
  });
});
