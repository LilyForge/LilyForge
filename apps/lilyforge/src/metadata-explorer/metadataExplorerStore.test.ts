// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { useMetadataExplorerStore } from './metadataExplorerStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

beforeEach(() => {
  useMetadataExplorerStore.setState({ source: null, status: 'idle', metadata: null });
});

describe('useMetadataExplorerStore', () => {
  it('stays idle without a source', async () => {
    const { client, request } = mockClient();
    await useMetadataExplorerStore.getState().load(client);
    expect(request).not.toHaveBeenCalled();
    expect(useMetadataExplorerStore.getState().status).toBe('idle');
  });

  it('queries project/metadata with the active source and loads the result', async () => {
    const { client, request } = mockClient();
    const metadata = { 'file-assignments': [], books: [], 'top-level-scores': [] };
    request.mockResolvedValue({ metadata });
    useMetadataExplorerStore.getState().setSource('file:///tmp/score.ly');

    await useMetadataExplorerStore.getState().load(client);

    expect(request).toHaveBeenCalledWith('project/metadata', { source: 'file:///tmp/score.ly' });
    expect(useMetadataExplorerStore.getState().status).toBe('loaded');
    expect(useMetadataExplorerStore.getState().metadata).toEqual(metadata);
  });

  it('reports unparseable, not error, when the backend returns no metadata', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    useMetadataExplorerStore.getState().setSource('file:///tmp/broken.ly');

    await useMetadataExplorerStore.getState().load(client);

    expect(useMetadataExplorerStore.getState().status).toBe('unparseable');
    expect(useMetadataExplorerStore.getState().metadata).toBeNull();
  });

  it('degrades to error rather than throwing on a transport failure', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('boom'));
    useMetadataExplorerStore.getState().setSource('file:///tmp/score.ly');

    await useMetadataExplorerStore.getState().load(client);

    expect(useMetadataExplorerStore.getState().status).toBe('error');
  });

  it('resets metadata and status when the source changes', () => {
    useMetadataExplorerStore.setState({
      source: 'file:///tmp/a.ly',
      status: 'loaded',
      metadata: { 'file-assignments': [], books: [], 'top-level-scores': [] },
    });

    useMetadataExplorerStore.getState().setSource('file:///tmp/b.ly');

    expect(useMetadataExplorerStore.getState().status).toBe('idle');
    expect(useMetadataExplorerStore.getState().metadata).toBeNull();
  });
});
