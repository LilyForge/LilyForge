// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { queryProjectMetadata } from './metadataExplorerActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

describe('queryProjectMetadata', () => {
  it('dispatches project/metadata with the source uri and unwraps the result', async () => {
    const { client, request } = mockClient();
    const metadata = {
      'file-assignments': [],
      books: [],
      'top-level-scores': [],
    };
    request.mockResolvedValue({ metadata });

    const result = await queryProjectMetadata(client, 'file:///tmp/score.ly');

    expect(request).toHaveBeenCalledWith('project/metadata', { source: 'file:///tmp/score.ly' });
    expect(result).toEqual(metadata);
  });

  it('returns null when the backend could not read or parse the file', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});

    const result = await queryProjectMetadata(client, 'file:///tmp/missing.ly');

    expect(result).toBeNull();
  });
});
