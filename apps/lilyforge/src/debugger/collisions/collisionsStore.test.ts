// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { traceCollisionsResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { useCollisionsStore } from './collisionsStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

const finding = (severity: traceCollisionsResult.CollisionSeverityDto) => ({
  participants: [],
  contact: 'collision' as const,
  kind: { kind: 'note-stem' as const },
  penetration: -0.2,
  interval: { start: 0, end: 1 },
  severity,
  evidence: [],
  completeness: { kind: 'complete' as const },
});

beforeEach(() => {
  useCollisionsStore.setState({ buildId: null, filters: {}, status: 'idle', findings: [] });
});

describe('useCollisionsStore', () => {
  it('reports no-instrumented-data and runs no request without a build id', async () => {
    const { client, request } = mockClient();
    await useCollisionsStore.getState().runQuery(client);
    expect(request).not.toHaveBeenCalled();
    expect(useCollisionsStore.getState().status).toBe('no-instrumented-data');
  });

  it('queries collisions for the current build and filters', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ collisions: [finding('high'), finding('low')] });
    useCollisionsStore.getState().setBuildId('build-1');
    useCollisionsStore.getState().setFilters({ page: 2, proximityThreshold: 0.3 });

    await useCollisionsStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledWith('trace/collisions', {
      build: 'build-1',
      page: 2,
      'proximity-threshold': 0.3,
      'severity-thresholds': undefined,
      axis: undefined,
    });
    expect(useCollisionsStore.getState().status).toBe('loaded');
    expect(useCollisionsStore.getState().findings).toHaveLength(2);
  });

  it('filters by severity client-side without a second request', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ collisions: [finding('high'), finding('low')] });
    useCollisionsStore.getState().setBuildId('build-1');
    useCollisionsStore.getState().setFilters({ severity: 'high' });

    await useCollisionsStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledTimes(1);
    expect(useCollisionsStore.getState().findings).toEqual([finding('high')]);
  });

  it('degrades to an error status rather than throwing', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('boom'));
    useCollisionsStore.getState().setBuildId('build-1');

    await useCollisionsStore.getState().runQuery(client);

    expect(useCollisionsStore.getState().status).toBe('error');
    expect(useCollisionsStore.getState().findings).toEqual([]);
  });

  it('resets findings and status when the build changes', () => {
    useCollisionsStore.setState({ findings: [finding('high')], status: 'loaded' });
    useCollisionsStore.getState().setBuildId('build-2');
    expect(useCollisionsStore.getState().findings).toEqual([]);
    expect(useCollisionsStore.getState().status).toBe('idle');
  });
});
