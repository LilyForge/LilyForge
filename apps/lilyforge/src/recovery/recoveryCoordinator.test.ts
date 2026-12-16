// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { OpenDocument } from '../editor/tabs/tabsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { recoveryGeneration } from './recoveryCoordinator.js';

function document(path: string, alternativeVersion: () => number): OpenDocument {
  return {
    path,
    model: { getAlternativeVersionId: alternativeVersion } as OpenDocument['model'],
    savedVersionId: 1,
    lineEnding: 'lf',
    hasBom: false,
  };
}

describe('recovery generations', () => {
  it('is stable for one Monaco version and advances when the model changes', () => {
    useProjectStore.setState({ project: { root: '/tmp/generation-a' } as never });
    let alternativeVersion = 2;
    const first = document('score.ly', () => alternativeVersion);

    const initial = recoveryGeneration(first);
    expect(recoveryGeneration(first)).toBe(initial);
    alternativeVersion = 3;
    expect(recoveryGeneration(first)).toBe(initial + 1);
  });

  it('continues monotonically when a closed file is reopened in a fresh model', () => {
    useProjectStore.setState({ project: { root: '/tmp/generation-b' } as never });
    const beforeClose = document('score.ly', () => 40);
    const savedGeneration = recoveryGeneration(beforeClose);
    const afterReopen = document('score.ly', () => 1);

    expect(recoveryGeneration(afterReopen)).toBe(savedGeneration + 1);
  });

  it('tracks identical relative paths independently in different projects', () => {
    useProjectStore.setState({ project: { root: '/tmp/generation-c1' } as never });
    const first = recoveryGeneration(document('score.ly', () => 10));
    useProjectStore.setState({ project: { root: '/tmp/generation-c2' } as never });
    const second = recoveryGeneration(document('score.ly', () => 1));

    expect(first).toBe(1);
    expect(second).toBe(1);
  });
});
