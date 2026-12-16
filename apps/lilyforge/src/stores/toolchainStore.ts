// SPDX-License-Identifier: GPL-3.0-or-later

import { create } from 'zustand';
import type { buildToolchain } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

/** The active LilyPond installation the status bar names. */
export interface ToolchainStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  toolchain: buildToolchain.ToolchainDto | null;
  error: BridgeRequestError | null;
  load: (client: BridgeClient) => Promise<void>;
}

export const useToolchainStore = create<ToolchainStore>((set) => ({
  status: 'idle',
  toolchain: null,
  error: null,
  load: async (client) => {
    set({ status: 'loading', error: null });
    try {
      const result = await client.request<undefined, buildToolchain.ActiveToolchainDto>(
        'build/toolchain',
        undefined,
      );
      set({ status: 'loaded', toolchain: result.toolchain ?? null });
    } catch (error) {
      set({
        status: 'error',
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },
}));
