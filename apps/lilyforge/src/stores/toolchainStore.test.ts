// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { useToolchainStore } from './toolchainStore.js';
import type { BridgeClient } from '../bridge/client.js';

function mockClient(implementation: (...args: unknown[]) => unknown) {
  const request = vi.fn(implementation);
  return { client: { request } as unknown as BridgeClient, request };
}

describe('useToolchainStore', () => {
  it('load reports the toolchain the query returns, unmodified', async () => {
    const toolchain = { version: '2.24.4', binary: '/usr/bin/lilypond' };
    const { client, request } = mockClient(() => Promise.resolve({ toolchain }));

    await useToolchainStore.getState().load(client);

    const state = useToolchainStore.getState();
    expect(state.status).toBe('loaded');
    expect(state.toolchain).toEqual(toolchain);
    expect(request).toHaveBeenCalledWith('build/toolchain', undefined);
  });

  it('reports toolchain: null honestly when discovery found nothing (not fabricated)', async () => {
    const { client } = mockClient(() => Promise.resolve({ toolchain: null }));
    await useToolchainStore.getState().load(client);
    expect(useToolchainStore.getState().toolchain).toBeNull();
    expect(useToolchainStore.getState().status).toBe('loaded');
  });
});
