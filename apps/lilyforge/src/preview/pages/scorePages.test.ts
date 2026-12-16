// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { scorePageIndices } from './scorePages.js';

const svg = (kind: string) => ({ format: 'svg', kind: { kind } });

describe('scorePageIndices', () => {
  it('leaves the cropped and preview files out, keeping the pages where the list has them', () => {
    const artifacts = [
      { format: 'manifest', kind: { kind: 'manifest' } },
      svg('cropped'),
      svg('preview'),
      svg('page'),
      svg('page'),
    ];
    expect(scorePageIndices(artifacts)).toEqual([3, 4]);
  });

  it('keeps a one-page score', () => {
    expect(scorePageIndices([svg('score'), svg('cropped')])).toEqual([0]);
  });

  it('shows the cut files when the build wrote nothing else', () => {
    expect(scorePageIndices([svg('cropped'), svg('preview')])).toEqual([0, 1]);
  });
});
