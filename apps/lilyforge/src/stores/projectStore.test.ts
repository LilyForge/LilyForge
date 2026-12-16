// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { useProjectStore } from './projectStore.js';
import type { BridgeClient } from '../bridge/client.js';

function mockClient(implementation: (...args: unknown[]) => unknown) {
  const request = vi.fn(implementation);
  const requestCancellable = vi.fn((...args: unknown[]) => ({
    result: request(...args) as Promise<unknown>,
    cancel: vi.fn(),
  }));
  return { client: { request, requestCancellable } as unknown as BridgeClient, request };
}

describe('useProjectStore', () => {
  it('restoreSession loads project and layout straight from the DTO, unmodified (no store decides)', async () => {
    const dto = { project: { name: 'Test Score', root: '/tmp/x' }, layout: { sidebar: true } };
    const { client, request } = mockClient(() => Promise.resolve(dto));

    await useProjectStore.getState().restoreSession(client);

    const state = useProjectStore.getState();
    expect(state.status).toBe('loaded');
    expect(state.project).toEqual(dto.project);
    expect(state.layout).toEqual(dto.layout);
    expect(request).toHaveBeenCalledWith('project/restore-session', undefined);
  });

  it('restoreSession with no project reports null, not an error (absence is data)', async () => {
    const { client } = mockClient(() => Promise.resolve({ project: null, layout: null }));
    await useProjectStore.getState().restoreSession(client);
    const state = useProjectStore.getState();
    expect(state.status).toBe('loaded');
    expect(state.project).toBeNull();
  });

  it('a failed request reports status "error" with the BridgeRequestError, not a thrown exception', async () => {
    const error = new BridgeRequestError({ code: 'internal', message: 'boom' });
    const { client } = mockClient(() => Promise.reject(error));

    await useProjectStore.getState().restoreSession(client);

    const state = useProjectStore.getState();
    expect(state.status).toBe('error');
    expect(state.error).toBe(error);
  });

  it('openProject records the opened project and layout, and dispatches through project/open', async () => {
    const dto = { project: { name: 'Score', root: '/tmp/opened' }, layout: { sidebar: false } };
    const { client, request } = mockClient(() => Promise.resolve(dto));

    const result = await useProjectStore.getState().openProject(client, '/tmp/opened');

    expect(result).toEqual(dto);
    const state = useProjectStore.getState();
    expect(state.status).toBe('loaded');
    expect(state.project).toEqual(dto.project);
    expect(state.layout).toEqual(dto.layout);
    expect(request).toHaveBeenCalledWith('project/open', { path: '/tmp/opened' });
  });

  it('openProject with a standalone-file result records active-file as pendingActiveFile', async () => {
    const dto = {
      project: { name: 'Score', root: '/tmp/opened' },
      layout: null,
      'active-file': 'score.ly',
    };
    const { client } = mockClient(() => Promise.resolve(dto));

    await useProjectStore.getState().openProject(client, '/tmp/opened/score.ly');

    expect(useProjectStore.getState().consumePendingActiveFile()).toBe('score.ly');
    // Consuming clears it — a second call must not re-open the same file a second time.
    expect(useProjectStore.getState().consumePendingActiveFile()).toBeNull();
  });

  it('openProject propagates a failure rather than swallowing it (unlike restoreSession)', async () => {
    const error = new BridgeRequestError({ code: 'invalid-request', message: 'no such path' });
    const { client } = mockClient(() => Promise.reject(error));

    await expect(useProjectStore.getState().openProject(client, '/no/such/path')).rejects.toBe(error);
  });

  it('closeProject clears the store back to idle and dispatches project/close', async () => {
    const { client, request } = mockClient(() => Promise.resolve({}));
    useProjectStore.setState({ status: 'loaded', project: { name: 'X', root: '/tmp/x' } as never, layout: {} });

    await useProjectStore.getState().closeProject(client);

    const state = useProjectStore.getState();
    expect(state.status).toBe('idle');
    expect(state.project).toBeNull();
    expect(state.layout).toBeNull();
    expect(request).toHaveBeenCalledWith('project/close', undefined);
  });
});
