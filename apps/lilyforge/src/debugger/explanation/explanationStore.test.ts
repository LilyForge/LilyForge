// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { useExplanationStore } from './explanationStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

beforeEach(() => {
  useExplanationStore.setState({ buildId: null, filters: {}, status: 'idle', explanation: null });
});

describe('useExplanationStore', () => {
  it('reports no-instrumented-data without a build id', async () => {
    const { client, request } = mockClient();
    await useExplanationStore.getState().runQuery(client);
    expect(request).not.toHaveBeenCalled();
    expect(useExplanationStore.getState().status).toBe('no-instrumented-data');
  });

  it('queries trace/explain with every filter, including compareWith', async () => {
    const { client, request } = mockClient();
    const explanation = { claims: [], remedies: [], completeness: { kind: 'complete' }, documentation: [], narrative: '' };
    request.mockResolvedValue({ explanation });
    useExplanationStore.getState().setBuildId('build-1');
    useExplanationStore.getState().setFilters({ page: 1, proximityThreshold: 0.4, compareWith: 'build-2' });

    await useExplanationStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledWith('trace/explain', {
      build: 'build-1',
      page: 1,
      'proximity-threshold': 0.4,
      'compare-with': 'build-2',
    });
    expect(useExplanationStore.getState().explanation).toEqual(explanation);
  });

  it('degrades to error rather than throwing', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('boom'));
    useExplanationStore.getState().setBuildId('build-1');
    await useExplanationStore.getState().runQuery(client);
    expect(useExplanationStore.getState().status).toBe('error');
  });
});
