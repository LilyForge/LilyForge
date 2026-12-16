// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Spacing/Break panel's own client-side state:
 * which build, which mode (horizontal spacing, line breaks, or page breaks — mirroring
 * `lilyforge grob spacing`'s own `--breaks`/`--pages` flags on a single command), and the last
 * result for that mode. Holds exactly the bridge-DTO shapes `trace/spacing`/`trace/break-analysis`
 * produce.
 */

import { create } from 'zustand';
import type { traceSpacingResult, traceBreakAnalysisResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { querySpacing, queryBreakAnalysis } from '../../trace/debuggerActions.js';

export type SpacingMode = 'horizontal' | 'line-breaks' | 'page-breaks';
export type SpacingStatus = 'idle' | 'loading' | 'loaded' | 'no-instrumented-data' | 'error';

export interface SpacingState {
  buildId: string | null;
  /**
   * The build the before/after mode compares `buildId` against, or `''` for "not comparing".
   *
   * In the store rather than in `SpacingPanel`'s own state: the Artifact
   * Manager routes two selected artifacts into this comparison (the "compare two compatible
   * SVG/PDF-derived geometry builds **through the existing diff engine**"), and a value the panel
   * owned privately would have meant a second diff surface instead.
   */
  compareWith: string;
  mode: SpacingMode;
  system: number | undefined;
  status: SpacingStatus;
  spacing: traceSpacingResult.SpacingAnalysisDto | null;
  breaks: traceBreakAnalysisResult.BreakAnalysisDto | null;

  setBuildId: (buildId: string | null) => void;
  setCompareWith: (compareWith: string) => void;
  setMode: (mode: SpacingMode) => void;
  setSystem: (system: number | undefined) => void;
  runQuery: (client: BridgeClient) => Promise<void>;
}

export const useSpacingStore = create<SpacingState>((set, get) => ({
  buildId: null,
  compareWith: '',
  mode: 'horizontal',
  system: undefined,
  status: 'idle',
  spacing: null,
  breaks: null,

  setBuildId: (buildId) => {
    set({ buildId, spacing: null, breaks: null, status: 'idle' });
  },

  setCompareWith: (compareWith) => {
    set({ compareWith });
  },

  setMode: (mode) => {
    set({ mode });
  },

  setSystem: (system) => {
    set({ system });
  },

  runQuery: async (client) => {
    const { buildId, mode, system } = get();
    if (!buildId) {
      set({ status: 'no-instrumented-data', spacing: null, breaks: null });
      return;
    }
    set({ status: 'loading' });
    try {
      if (mode === 'horizontal') {
        const spacing = await querySpacing(client, buildId, system);
        set({ status: 'loaded', spacing, breaks: null });
      } else {
        const scope = mode === 'line-breaks' ? 'line' : 'page';
        const breaks = await queryBreakAnalysis(client, buildId, scope);
        set({ status: 'loaded', breaks, spacing: null });
      }
    } catch {
      set({ status: 'error', spacing: null, breaks: null });
    }
  },
}));
