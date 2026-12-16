// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTargetStore, watchTargetsForFileChanges } from './targetStore.js';
import type { BridgeClient } from '../bridge/client.js';

type Listener = (event: { topic: string; payload: unknown }) => void;

function fakeClient() {
  let listener: Listener | undefined;
  const request = vi.fn(() =>
    Promise.resolve({
      targets: [],
      profiles: [],
      'default-profile': 'default',
      'default-target': null,
    }),
  );
  const client = {
    request,
    onEvent: (callback: Listener) => {
      listener = callback;
      return () => {
        listener = undefined;
      };
    },
  } as unknown as BridgeClient;
  return {
    client,
    request,
    emit: (payload: unknown) => listener?.({ topic: 'project/file-changed', payload }),
  };
}

describe('watchTargetsForFileChanges', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    useTargetStore.getState().reset();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('reloads the target list once when a score appears', async () => {
    const { client, request, emit } = fakeClient();
    watchTargetsForFileChanges(client);

    emit({ root: '/p', changed: [{ path: 'test.ly' }], removed: [] });
    emit({ root: '/p', changed: [{ path: 'test.ly' }], removed: [] });
    await vi.advanceTimersByTimeAsync(300);

    expect(request).toHaveBeenCalledTimes(1);
    expect(request).toHaveBeenCalledWith('target/list', undefined);
  });

  it('ignores changes that cannot alter the entry points', async () => {
    const { client, request, emit } = fakeClient();
    watchTargetsForFileChanges(client);

    emit({ root: '/p', changed: [{ path: 'notes.txt' }], removed: [] });
    await vi.advanceTimersByTimeAsync(300);

    expect(request).not.toHaveBeenCalled();
  });

  it('stops listening once unsubscribed', async () => {
    const { client, request, emit } = fakeClient();
    const stop = watchTargetsForFileChanges(client);
    stop();

    emit({ root: '/p', changed: [{ path: 'test.ly' }], removed: [] });
    await vi.advanceTimersByTimeAsync(300);

    expect(request).not.toHaveBeenCalled();
  });
});
