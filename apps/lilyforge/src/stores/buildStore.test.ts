// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi, beforeEach } from 'vitest';
import { useBuildStore } from './buildStore.js';
import type { BridgeClient } from '../bridge/client.js';

function mockClient() {
  const listeners: ((event: { topic: string; payload: unknown }) => void)[] = [];
  const request = vi.fn();
  const onEvent = vi.fn((listener: (event: { topic: string; payload: unknown }) => void) => {
    listeners.push(listener);
    return () => {
      const index = listeners.indexOf(listener);
      if (index >= 0) {
        listeners.splice(index, 1);
      }
    };
  });
  const emit = (topic: string, payload: unknown): void => {
    for (const listener of listeners) {
      listener({ topic, payload });
    }
  };
  return { client: { request, onEvent } as unknown as BridgeClient, request, emit };
}

describe('useBuildStore', () => {
  beforeEach(() => {
    useBuildStore.setState({
      status: 'idle',
      queue: [],
      history: [],
      progress: {},
      logs: {},
      toolchains: [],
      autoBuild: false,
      error: null,
    });
  });

  it('init fetches the initial snapshot via build/queue', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ queue: [], history: [] });

    useBuildStore.getState().init(client);
    await vi.waitFor(() => {
      expect(useBuildStore.getState().status).toBe('loaded');
    });
    expect(request).toHaveBeenCalledWith('build/queue', undefined);
  });

  it('a build/queue-changed event replaces the queue and history verbatim', () => {
    const { client, emit } = mockClient();
    useBuildStore.getState().init(client);

    const queue = [{ id: '1', target: 'score.ly (default)', priority: 'user-initiated', state: 'running', 'requested-at': 1 }];
    const history: unknown[] = [];
    emit('build/queue-changed', { queue, history });

    expect(useBuildStore.getState().queue).toEqual(queue);
    expect(useBuildStore.getState().history).toEqual(history);
  });

  it('a progress event is keyed by the id embedded in its topic', () => {
    const { client, emit } = mockClient();
    useBuildStore.getState().init(client);

    emit('build/42/progress', { phase: { phase: 'parsing' }, 'elapsed-ms': 12 });

    expect(useBuildStore.getState().progress['42']).toEqual({
      phase: { phase: 'parsing' },
      'elapsed-ms': 12,
    });
  });

  it('a log event replaces the previous snapshot for the same id (cumulative, not appended)', () => {
    const { client, emit } = mockClient();
    useBuildStore.getState().init(client);

    emit('build/7/log', { lines: [{ seq: 1, stream: 'stdout', text: 'a' }], elided: 0 });
    emit('build/7/log', {
      lines: [
        { seq: 1, stream: 'stdout', text: 'a' },
        { seq: 2, stream: 'stdout', text: 'b' },
      ],
      elided: 0,
    });

    expect(useBuildStore.getState().logs['7']?.lines).toHaveLength(2);
  });

  it('progress/log for an id are dropped once it leaves the queue', () => {
    const { client, emit } = mockClient();
    useBuildStore.getState().init(client);

    emit('build/9/progress', { phase: { phase: 'drawing' }, 'elapsed-ms': 5 });
    expect(useBuildStore.getState().progress['9']).toBeDefined();

    emit('build/queue-changed', { queue: [], history: [] });
    expect(useBuildStore.getState().progress['9']).toBeUndefined();
  });

  it('run posts to build/run and refreshes the snapshot', async () => {
    const { client, request } = mockClient();
    request.mockImplementation((method: string) => {
      if (method === 'build/run') {
        return Promise.resolve({ id: '5' });
      }
      return Promise.resolve({ queue: [], history: [] });
    });

    const id = await useBuildStore.getState().run(client, { trust: true });
    expect(id).toBe('5');
    expect(request).toHaveBeenCalledWith('build/run', { trust: true });
  });

  it('cancel never throws even if the backend reports an unknown id', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('nope'));
    await expect(useBuildStore.getState().cancel(client, 'ghost')).resolves.toBeUndefined();
  });
});
