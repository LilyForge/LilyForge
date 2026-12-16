// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { useToolchainManagerStore } from './toolchainManagerStore.js';
import { useToolchainStore } from './toolchainStore.js';
import type { BridgeClient } from '../bridge/client.js';

describe('useToolchainManagerStore', () => {
  it('refreshes the status bar toolchain after registering an installation', async () => {
    const toolchain = { version: '2.24.1', binary: 'C:/lilypond/bin/lilypond.exe' };
    const request = vi.fn((method: string) => {
      if (method === 'build/toolchain') {
        return Promise.resolve({ toolchain });
      }
      return Promise.resolve({ inventory: { toolchains: [] }, registrations: [], summary: '' });
    });
    const client = { request } as unknown as BridgeClient;
    useToolchainStore.setState({ status: 'loaded', toolchain: null, error: null });

    await useToolchainManagerStore.getState().register(client, toolchain.binary);

    await vi.waitFor(() => {
      expect(useToolchainStore.getState().toolchain).toEqual(toolchain);
    });
    expect(request).toHaveBeenCalledWith('build/toolchain', undefined);
  });
});
