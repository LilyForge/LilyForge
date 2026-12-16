// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Metadata Explorer's own client-side state: which
 * source file is being explored, and the last `ProjectMetadataDto` for it. Holds exactly the
 * bridge-DTO shape `project/metadata` produces — matching every other store's own convention.
 */

import { create } from 'zustand';
import type { projectMetadataResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { queryProjectMetadata } from './metadataExplorerActions.js';

export type MetadataExplorerStatus = 'idle' | 'loading' | 'loaded' | 'unparseable' | 'error';

export interface MetadataExplorerState {
  source: string | null;
  status: MetadataExplorerStatus;
  metadata: projectMetadataResult.ProjectMetadataDto | null;

  setSource: (source: string | null) => void;
  load: (client: BridgeClient) => Promise<void>;
}

export const useMetadataExplorerStore = create<MetadataExplorerState>((set, get) => ({
  source: null,
  status: 'idle',
  metadata: null,

  setSource: (source) => {
    set({ source, metadata: null, status: 'idle' });
  },

  load: async (client) => {
    const { source } = get();
    if (!source) {
      set({ status: 'idle', metadata: null });
      return;
    }
    set({ status: 'loading' });
    try {
      const metadata = await queryProjectMetadata(client, source);
      set({ status: metadata ? 'loaded' : 'unparseable', metadata });
    } catch {
      set({ status: 'error', metadata: null });
    }
  },
}));
