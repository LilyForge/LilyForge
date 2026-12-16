// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { projectFileChanged } from '@lilyforge/lilybridge-client';
import { buildFileTree } from './buildFileTree.js';

type ProjectFileDto = projectFileChanged.ProjectFileDto;

function file(path: string, overrides: Partial<ProjectFileDto> = {}): ProjectFileDto {
  return {
    path,
    role: 'standalone',
    'is-entry-point': false,
    'is-included': false,
    ...overrides,
  };
}

describe('buildFileTree', () => {
  it('nests files under synthesised directory nodes matching their path segments', () => {
    const { nodes } = buildFileTree([file('score.ly'), file('parts/violin.ly')], () => null);

    expect(nodes.map((node) => node.id)).toEqual(['parts', 'score.ly']);
    const parts = nodes.find((node) => node.id === 'parts');
    expect(parts?.children?.map((child) => child.id)).toEqual(['parts/violin.ly']);
  });

  it('sorts directories before files, then alphabetically within each group', () => {
    const { nodes } = buildFileTree(
      [file('b.ly'), file('a.ly'), file('zeta/inner.ly'), file('alpha/inner.ly')],
      () => null,
    );

    expect(nodes.map((node) => node.id)).toEqual(['alpha', 'zeta', 'a.ly', 'b.ly']);
  });

  it('shares one directory node for every file under it', () => {
    const { nodes } = buildFileTree([file('parts/violin.ly'), file('parts/cello.ly')], () => null);

    expect(nodes).toHaveLength(1);
    expect(nodes[0]?.children?.map((child) => child.id)).toEqual(['parts/cello.ly', 'parts/violin.ly']);
  });

  it('indexes every file by its path for lookup', () => {
    const violin = file('parts/violin.ly');
    const { filesById } = buildFileTree([violin], () => null);

    expect(filesById.get('parts/violin.ly')).toBe(violin);
    expect(filesById.get('parts')).toBeUndefined();
  });

  it('calls the decorator once per file, never per directory', () => {
    const decorated: string[] = [];
    buildFileTree([file('score.ly'), file('parts/violin.ly')], (f) => {
      decorated.push(f.path);
      return null;
    });

    expect(decorated.sort()).toEqual(['parts/violin.ly', 'score.ly']);
  });
});
