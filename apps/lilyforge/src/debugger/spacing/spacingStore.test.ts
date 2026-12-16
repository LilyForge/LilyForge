// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { useSpacingStore } from './spacingStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

beforeEach(() => {
  useSpacingStore.setState({
    buildId: null,
    mode: 'horizontal',
    system: undefined,
    status: 'idle',
    spacing: null,
    breaks: null,
  });
});

describe('useSpacingStore', () => {
  it('reports no-instrumented-data without a build id', async () => {
    const { client, request } = mockClient();
    await useSpacingStore.getState().runQuery(client);
    expect(request).not.toHaveBeenCalled();
    expect(useSpacingStore.getState().status).toBe('no-instrumented-data');
  });

  it('queries trace/spacing in horizontal mode', async () => {
    const { client, request } = mockClient();
    const analysis = { columns: [], classification: 'unknown', completeness: { kind: 'complete' } };
    request.mockResolvedValue({ analysis });
    useSpacingStore.getState().setBuildId('build-1');
    useSpacingStore.getState().setSystem(1);

    await useSpacingStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledWith('trace/spacing', { build: 'build-1', system: 1 });
    expect(useSpacingStore.getState().spacing).toEqual(analysis);
    expect(useSpacingStore.getState().breaks).toBeNull();
  });

  it('queries trace/break-analysis with scope line in line-breaks mode', async () => {
    const { client, request } = mockClient();
    const analysis = { scope: 'line', candidates: [], completeness: { kind: 'complete' } };
    request.mockResolvedValue({ analysis });
    useSpacingStore.getState().setBuildId('build-1');
    useSpacingStore.getState().setMode('line-breaks');

    await useSpacingStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledWith('trace/break-analysis', { build: 'build-1', scope: 'line' });
    expect(useSpacingStore.getState().breaks).toEqual(analysis);
    expect(useSpacingStore.getState().spacing).toBeNull();
  });

  it('queries trace/break-analysis with scope page in page-breaks mode', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ analysis: null });
    useSpacingStore.getState().setBuildId('build-1');
    useSpacingStore.getState().setMode('page-breaks');

    await useSpacingStore.getState().runQuery(client);

    expect(request).toHaveBeenCalledWith('trace/break-analysis', { build: 'build-1', scope: 'page' });
  });

  it('degrades to error rather than throwing', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('boom'));
    useSpacingStore.getState().setBuildId('build-1');
    await useSpacingStore.getState().runQuery(client);
    expect(useSpacingStore.getState().status).toBe('error');
  });
});
