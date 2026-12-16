// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { resolveRegionToSource, resolveSourceToRegions } from './pointClickActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

describe('resolveRegionToSource', () => {
  it('dispatches pointclick/at-region with the build id and region, and returns the position', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({
      position: { uri: 'file:///scores/score.ly', position: { line: 1, character: 2 } },
    });

    const region = { 'artifact-index': 0, 'element-index': 3 };
    const result = await resolveRegionToSource(client, 'build-1', region);

    expect(request).toHaveBeenCalledWith('pointclick/at-region', { build: 'build-1', region });
    expect(result).toEqual({ uri: 'file:///scores/score.ly', position: { line: 1, character: 2 } });
  });

  it('returns null, not throwing, when the backend reports no correspondence', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    const result = await resolveRegionToSource(client, 'build-1', {
      'artifact-index': 0,
      'element-index': 0,
    });
    expect(result).toBeNull();
  });
});

describe('resolveSourceToRegions', () => {
  it('dispatches pointclick/at-source with the build id and position, and returns every region', async () => {
    const { client, request } = mockClient();
    const regions = [
      { 'artifact-index': 0, 'element-index': 1 },
      { 'artifact-index': 0, 'element-index': 4 },
    ];
    request.mockResolvedValue({ regions });

    const position = { uri: 'file:///scores/score.ly', position: { line: 0, character: 0 } };
    const result = await resolveSourceToRegions(client, 'build-1', position);

    expect(request).toHaveBeenCalledWith('pointclick/at-source', { build: 'build-1', position });
    // The one-to-many case: every returned region is kept, never truncated to a first one.
    expect(result).toEqual(regions);
  });

  it('returns an empty array, not throwing, when nothing is highlighted', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ regions: [] });
    const result = await resolveSourceToRegions(client, 'build-1', {
      uri: 'file:///scores/score.ly',
      position: { line: 0, character: 0 },
    });
    expect(result).toEqual([]);
  });

  it('sends `end` alongside a selection, for every region within the range', async () => {
    const { client, request } = mockClient();
    const regions = [
      { 'artifact-index': 0, 'element-index': 0 },
      { 'artifact-index': 0, 'element-index': 1 },
    ];
    request.mockResolvedValue({ regions });

    const position = { uri: 'file:///scores/score.ly', position: { line: 0, character: 2 } };
    const end = { line: 0, character: 8 };
    const result = await resolveSourceToRegions(client, 'build-1', position, end);

    expect(request).toHaveBeenCalledWith('pointclick/at-source', { build: 'build-1', position, end });
    expect(result).toEqual(regions);
  });

  it('omits `end` entirely for a plain point query, not just leaving it undefined', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ regions: [] });
    const position = { uri: 'file:///scores/score.ly', position: { line: 0, character: 0 } };

    await resolveSourceToRegions(client, 'build-1', position);

    const [, params] = request.mock.calls[0] as [string, Record<string, unknown>];
    expect('end' in params).toBe(false);
  });
});
