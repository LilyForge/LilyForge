// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { useGrobInspectorStore } from './grobInspectorStore.js';

const id = {
  'grob-type': 'BarLine',
  'context-path': ['Staff', 'Score'],
  moment: { main: { numer: 1, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

describe('useGrobInspectorStore.setBuildId', () => {
  it('keeps the selection for the build already browsed and drops it for another', () => {
    useGrobInspectorStore.setState({ buildId: 'build-1', selected: new Map([['key', id]]) });

    useGrobInspectorStore.getState().setBuildId('build-1');
    expect(useGrobInspectorStore.getState().selected.size).toBe(1);

    useGrobInspectorStore.getState().setBuildId('build-2');
    expect(useGrobInspectorStore.getState().selected.size).toBe(0);
  });
});
