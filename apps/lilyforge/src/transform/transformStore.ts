// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The transformation dialog's state over the Rust-owned `transform` domain.
 *
 * A plan is made against the text the editor holds — every open buffer is sent as an overlay —
 * and against the selection captured when the dialog opened, so moving the cursor while choosing
 * parameters does not retarget the transformation. A plan answer that arrives after the
 * parameters changed again is dropped: only the newest request's answer is shown.
 *
 * The catalogue is asked for the dialog's own file, because the note-name languages and contexts
 * it offers belong to the LilyPond release that file's compilation unit is read with; the answer
 * names that release, and whether it only approximates the one declared.
 *
 * A syntax check re-sends the plan request with the bases the preview showed: the bridge re-plans
 * from the same sources — open buffers as overlays, every other file as it is on disk — and
 * compares each document's real base with its planned text, or answers that the sources no longer
 * produce the plan shown. The dialog never reads project files itself.
 *
 * Parameters are remembered per operation for the session, and only parameters: never source
 * text, which the recovery store already owns.
 */

import { create } from 'zustand';
import type {
  transformCatalog,
  transformCatalogResult,
  transformCheck,
  transformCheckResult,
  transformPlan,
  transformPlanResult,
} from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { applyPlan, type ApplyOutcome } from './applyPlan.js';
import { buildOperation, type FieldValues, type OperationId } from './transformRequest.js';

export type Catalog = transformCatalogResult.TransformCatalogDto;
export type PlanResult = transformPlanResult.TransformPlanResultDto;
export type CheckResult = transformCheckResult.TransformCheckResultDto;

export interface TransformTarget {
  path: string;
  selection: transformPlan.RangeDto;
}

export interface TransformStore {
  open: boolean;
  target: TransformTarget | null;
  operationId: OperationId;
  catalog: Catalog | null;
  /** The file the catalogue was read for. */
  catalogPath: string | null;
  values: FieldValues;
  /** Last parameters per operation, for this session. */
  remembered: Partial<Record<OperationId, FieldValues>>;
  status: 'idle' | 'planning' | 'planned' | 'applying' | 'error';
  result: PlanResult | null;
  /** The request `result` answers; a check re-sends it. */
  request: transformPlan.TransformPlanParamsDto | null;
  check: CheckResult | null;
  outcome: ApplyOutcome | null;
  generation: number;
  openFor: (target: TransformTarget, operationId?: OperationId) => void;
  close: () => void;
  selectOperation: (operationId: OperationId) => void;
  setValue: (name: string, value: string | boolean) => void;
  loadCatalog: (client: BridgeClient) => Promise<void>;
  plan: (client: BridgeClient) => Promise<void>;
  runCheck: (client: BridgeClient) => Promise<void>;
  apply: (client: BridgeClient) => Promise<ApplyOutcome | null>;
}

function overlays(): transformPlan.TransformOverlayDto[] {
  return Object.values(useTabsStore.getState().documents).map((document) => ({
    path: document.path,
    content: document.model.getValue(),
  }));
}

export const useTransformStore = create<TransformStore>((set, get) => ({
  open: false,
  target: null,
  operationId: 'transpose',
  catalog: null,
  catalogPath: null,
  values: {},
  remembered: {},
  status: 'idle',
  result: null,
  request: null,
  check: null,
  outcome: null,
  generation: 0,
  openFor: (target, operationId) => {
    const chosen = operationId ?? get().operationId;
    set((state) => ({
      open: true,
      target,
      operationId: chosen,
      values: state.remembered[chosen] ?? {},
      status: 'idle',
      result: null,
      check: null,
      outcome: null,
      generation: state.generation + 1,
    }));
  },
  close: () => { set((state) => ({ open: false, result: null, check: null, outcome: null, status: 'idle', generation: state.generation + 1 })); },
  selectOperation: (operationId) => {
    set((state) => ({
      operationId,
      values: state.remembered[operationId] ?? {},
      result: null,
      check: null,
      outcome: null,
      status: 'idle',
      generation: state.generation + 1,
    }));
  },
  setValue: (name, value) => {
    set((state) => {
      const values = { ...state.values, [name]: value };
      return {
        values,
        remembered: { ...state.remembered, [state.operationId]: values },
        result: null,
        check: null,
        outcome: null,
        status: 'idle',
        generation: state.generation + 1,
      };
    });
  },
  loadCatalog: async (client) => {
    const path = get().target?.path ?? null;
    if (get().catalog && get().catalogPath === path) {
      return;
    }
    const catalog = await client.request<transformCatalog.TransformCatalogParamsDto, Catalog>('transform/catalog', {
      path,
      overlays: path === null ? [] : overlays(),
    });
    if (get().target?.path === path || path === null) {
      set({ catalog, catalogPath: path });
    }
  },
  plan: async (client) => {
    const { catalog, operationId, values, target } = get();
    const info = catalog?.operations.find((operation) => operation.id === operationId);
    if (!info || !target) {
      return;
    }
    const { operation } = buildOperation(info, values);
    if (!operation) {
      return;
    }
    const generation = get().generation + 1;
    set({ status: 'planning', generation, outcome: null, check: null });
    try {
      const request: transformPlan.TransformPlanParamsDto = {
        path: target.path,
        selection: target.selection,
        operation,
        overlays: overlays(),
      };
      const result = await client.request<transformPlan.TransformPlanParamsDto, PlanResult>('transform/plan', request);
      if (get().generation === generation) {
        set({ status: 'planned', result, request });
      }
    } catch {
      if (get().generation === generation) {
        set({ status: 'error', result: null });
      }
    }
  },
  runCheck: async (client) => {
    const plan = get().result?.plan;
    const request = get().request;
    if (!plan || !request) {
      return;
    }
    const generation = get().generation;
    const check = await client.request<transformCheck.TransformCheckParamsDto, CheckResult>('transform/check', {
      plan: { ...request, overlays: overlays() },
      revisions: plan.changes.map((change) => ({ path: change.path, 'base-revision': change['base-revision'] })),
    });
    if (get().generation === generation) {
      set({ check });
    }
  },
  apply: async (client) => {
    const plan = get().result?.plan;
    if (!plan) {
      return null;
    }
    set({ status: 'applying' });
    const outcome = await applyPlan(client, plan);
    set({ outcome, status: outcome.applied ? 'idle' : 'planned', open: !outcome.applied });
    return outcome;
  },
}));
