// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Scheme console's own client-side state: the
 * platform isolation statement (fetched once, fresh, from the backend — never hand-copied static
 * text), the current expression and its evaluation result, and the breakpoint filter with its own
 * snapshot results. Holds exactly the bridge-DTO shapes `trace/platform-capability`/`trace/eval`/
 * `trace/breakpoints` produce.
 */

import { create } from 'zustand';
import type {
  tracePlatformCapabilityResult,
  traceEvalResult,
  traceBreakpoints,
  traceBreakpointsResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import {
  queryPlatformCapability,
  evalSchemeCancellable,
  queryBreakpoints,
} from '../../trace/debuggerActions.js';

export type EvalStatus = 'idle' | 'evaluating' | 'evaluated' | 'error';
export type BreakpointsStatus = 'idle' | 'running' | 'done' | 'error';

export interface BreakpointFilterState {
  grobType: string;
  property: string;
  contextPrefix: string;
  hitCount: string;
}

export const EMPTY_BREAKPOINT_FILTER: BreakpointFilterState = {
  grobType: '',
  property: '',
  contextPrefix: '',
  hitCount: '',
};

export interface SchemeConsoleState {
  capability: tracePlatformCapabilityResult.PlatformCapabilityDto | null;
  capabilityError: string | null;
  loadCapability: (client: BridgeClient) => Promise<void>;

  expression: string;
  setExpression: (expression: string) => void;
  timeoutSecs: number | undefined;
  setTimeoutSecs: (timeoutSecs: number | undefined) => void;
  evalStatus: EvalStatus;
  evalError: string | null;
  evalResult: traceEvalResult.SchemeEvalResultDto | null;
  evaluate: (client: BridgeClient, trust: boolean) => Promise<traceEvalResult.SchemeEvalResultDto>;
  /** Cancel the in-flight evaluation, if there is one; a harmless no-op otherwise. */
  cancelEvaluation: () => void;

  breakpointFilter: BreakpointFilterState;
  setBreakpointFilter: (filter: BreakpointFilterState) => void;
  breakpointsStatus: BreakpointsStatus;
  breakpointsResult: traceBreakpointsResult.BreakpointsResultDto | null;
  runBreakpoints: (client: BridgeClient) => Promise<void>;
}

function resolveSpec(filter: BreakpointFilterState): traceBreakpoints.BreakpointSpecDto {
  return {
    'grob-type': filter.grobType.trim() || undefined,
    property: filter.property.trim() || undefined,
    'context-prefix': filter.contextPrefix.trim()
      ? filter.contextPrefix.split('/').map((segment) => segment.trim()).filter(Boolean)
      : undefined,
    'hit-count': filter.hitCount.trim() ? Number(filter.hitCount) : undefined,
  };
}

let pendingCancel: (() => void) | null = null;

export const useSchemeConsoleStore = create<SchemeConsoleState>((set, get) => ({
  capability: null,
  capabilityError: null,
  loadCapability: async (client) => {
    try {
      const capability = await queryPlatformCapability(client);
      set({ capability, capabilityError: null });
    } catch (error) {
      set({ capabilityError: error instanceof Error ? error.message : String(error) });
    }
  },

  expression: '',
  setExpression: (expression) => { set({ expression }); },
  timeoutSecs: undefined,
  setTimeoutSecs: (timeoutSecs) => { set({ timeoutSecs }); },
  evalStatus: 'idle',
  evalError: null,
  evalResult: null,
  evaluate: async (client, trust) => {
    const { expression, timeoutSecs } = get();
    set({ evalStatus: 'evaluating', evalError: null });
    const { result, cancel } = evalSchemeCancellable(client, expression, trust, { timeoutSecs });
    pendingCancel = cancel;
    try {
      const evalResult = await result;
      set({ evalStatus: 'evaluated', evalResult });
      return evalResult;
    } catch (error) {
      set({ evalStatus: 'error', evalError: error instanceof Error ? error.message : String(error) });
      throw error;
    } finally {
      pendingCancel = null;
    }
  },
  cancelEvaluation: () => {
    pendingCancel?.();
  },

  breakpointFilter: EMPTY_BREAKPOINT_FILTER,
  setBreakpointFilter: (filter) => { set({ breakpointFilter: filter }); },
  breakpointsStatus: 'idle',
  breakpointsResult: null,
  runBreakpoints: async (client) => {
    const { breakpointFilter } = get();
    set({ breakpointsStatus: 'running' });
    try {
      const result = await queryBreakpoints(client, resolveSpec(breakpointFilter));
      set({ breakpointsStatus: 'done', breakpointsResult: result });
    } catch {
      set({ breakpointsStatus: 'error', breakpointsResult: null });
    }
  },
}));
