// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Collisions panel's own client-side state: which
 * build's instrumented manifest is being analysed, the current filters (mirroring
 * `lilyforge grob collisions`'s own flags — page, proximity threshold, severity), and the last
 * result. Holds exactly the bridge-DTO shapes `trace/collisions` produces, the same "no selector
 * computes a decision" discipline `grobInspectorStore.ts` already establishes.
 */

import { create } from 'zustand';
import type { traceCollisions, traceCollisionsResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { queryCollisions } from '../../trace/debuggerActions.js';

export type CollisionsStatus = 'idle' | 'loading' | 'loaded' | 'no-instrumented-data' | 'error';

export interface CollisionsFilters {
  page?: number;
  proximityThreshold?: number;
  severity?: traceCollisionsResult.CollisionSeverityDto;
  axis?: traceCollisions.SweepAxisDto;
}

export interface CollisionsState {
  buildId: string | null;
  filters: CollisionsFilters;
  status: CollisionsStatus;
  findings: traceCollisionsResult.CollisionDto[];

  setBuildId: (buildId: string | null) => void;
  setFilters: (filters: CollisionsFilters) => void;
  runQuery: (client: BridgeClient) => Promise<void>;
}

export const useCollisionsStore = create<CollisionsState>((set, get) => ({
  buildId: null,
  filters: {},
  status: 'idle',
  findings: [],

  setBuildId: (buildId) => {
    set({ buildId, findings: [], status: 'idle' });
  },

  setFilters: (filters) => {
    set({ filters });
  },

  runQuery: async (client) => {
    const { buildId, filters } = get();
    if (!buildId) {
      set({ status: 'no-instrumented-data', findings: [] });
      return;
    }
    set({ status: 'loading' });
    try {
      const findings = await queryCollisions(client, buildId, {
        page: filters.page,
        proximityThreshold: filters.proximityThreshold,
        axis: filters.axis,
      });
      // Severity is filtered client-side: it is a display refinement over an already-fetched
      // result, not a second round trip — `lilyforge grob collisions` itself has no `--severity`
      // flag to mirror either.
      const filtered = filters.severity
        ? findings.filter((finding) => finding.severity === filters.severity)
        : findings;
      set({ status: 'loaded', findings: filtered });
    } catch {
      set({ status: 'error', findings: [] });
    }
  },
}));
