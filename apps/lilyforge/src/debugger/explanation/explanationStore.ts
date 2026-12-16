// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Explanation display's own client-side state:
 * which build, the underlying collision-analysis filters, an optional second build to diff
 * against, and the last `ExplanationDto`. Holds exactly the bridge-DTO shape `trace/explain`
 * produces.
 */

import { create } from 'zustand';
import type { traceExplainResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { queryExplanation } from '../../trace/debuggerActions.js';

export type ExplanationStatus = 'idle' | 'loading' | 'loaded' | 'no-instrumented-data' | 'error';

export interface ExplanationFilters {
  page?: number;
  proximityThreshold?: number;
  compareWith?: string;
}

export interface ExplanationState {
  buildId: string | null;
  filters: ExplanationFilters;
  status: ExplanationStatus;
  explanation: traceExplainResult.ExplanationDto | null;

  setBuildId: (buildId: string | null) => void;
  setFilters: (filters: ExplanationFilters) => void;
  runQuery: (client: BridgeClient) => Promise<void>;
}

export const useExplanationStore = create<ExplanationState>((set, get) => ({
  buildId: null,
  filters: {},
  status: 'idle',
  explanation: null,

  setBuildId: (buildId) => {
    set({ buildId, explanation: null, status: 'idle' });
  },

  setFilters: (filters) => {
    set({ filters });
  },

  runQuery: async (client) => {
    const { buildId, filters } = get();
    if (!buildId) {
      set({ status: 'no-instrumented-data', explanation: null });
      return;
    }
    set({ status: 'loading' });
    try {
      const explanation = await queryExplanation(client, buildId, filters);
      set({ status: 'loaded', explanation });
    } catch {
      set({ status: 'error', explanation: null });
    }
  },
}));
