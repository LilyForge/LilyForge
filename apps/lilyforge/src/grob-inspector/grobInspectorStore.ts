// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Grob Inspector's own client-side state: which
 * build's instrumented manifest is being browsed, the current query filters, the last query
 * result, and which grobs are selected (the multi-select comparison) with their loaded detail.
 * Holds exactly the bridge-DTO shapes `grob/query`/`grob/inspect` produce — no selector here
 * computes a decision (the shell's established store convention); selection
 * itself is genuinely client-only UI state with no backend DTO opinion, the same kind of
 * documented exception `preview/previewStore.ts`'s own module doc explains for zoom/scroll.
 */

import { create } from 'zustand';
import type { grobInspect, grobInspectResult, grobQueryResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { inspectGrob, queryGrobs, type GrobQueryFilters } from '../grob/grobActions.js';
import { grobIdKey } from '../grob/grobId.js';
import { beginPerformanceMeasurement } from '../performance.js';

export type GrobQueryStatus = 'idle' | 'loading' | 'loaded' | 'no-instrumented-data' | 'error';

export interface GrobInspectorState {
  buildId: string | null;
  filters: GrobQueryFilters;
  status: GrobQueryStatus;
  results: grobQueryResult.GrobSummaryDto[];
  /** Keyed by `grobIdKey` — insertion order is display order (the multi-select comparison). */
  selected: Map<string, grobInspect.GrobIdDto>;
  details: Map<string, grobInspectResult.GrobDetailDto>;

  setBuildId: (buildId: string | null) => void;
  setFilters: (filters: GrobQueryFilters) => void;
  runQuery: (client: BridgeClient) => Promise<void>;
  toggleSelection: (client: BridgeClient, id: grobInspect.GrobIdDto) => Promise<void>;
  /** Select `id` (and load its detail) without toggling an already-selected grob back off — what
   * an action *elsewhere* in the workbench means by "show me this grob", per
   * the design system's "do not create a second selection
   * model": the preview's context menu reveals a grob into this same selection, it does not keep
   * one of its own. `buildId` is the build the caller found the grob in — adopted here when it is
   * not the one currently browsed, exactly as `setBuildId` would, since a `GrobIdDto` is only
   * meaningful against the manifest it came from. */
  revealGrob: (
    client: BridgeClient,
    buildId: string,
    id: grobInspect.GrobIdDto,
  ) => Promise<void>;
  clearSelection: () => void;
}

export const useGrobInspectorStore = create<GrobInspectorState>((set, get) => ({
  buildId: null,
  filters: {},
  status: 'idle',
  results: [],
  selected: new Map(),
  details: new Map(),

  setBuildId: (buildId) => {
    // The panel adopts the current build when it mounts, which may be right after a "show me this
    // grob" from elsewhere opened it: the same build again must not drop that selection.
    if (buildId === get().buildId) {
      return;
    }
    // A different build invalidates every previous result: `GrobIdDto`s from one manifest are not
    // comparable to another's (`crate::grob::GrobState` is keyed by build id for the same reason).
    set({ buildId, results: [], selected: new Map(), details: new Map(), status: 'idle' });
  },

  setFilters: (filters) => {
    set({ filters });
  },

  runQuery: async (client) => {
    const { buildId, filters } = get();
    if (!buildId) {
      set({ status: 'no-instrumented-data', results: [] });
      return;
    }
    set({ status: 'loading' });
    const finishMeasurement = beginPerformanceMeasurement('grob-query');
    try {
      const results = await queryGrobs(client, buildId, filters);
      set({ status: 'loaded', results });
    } catch {
      set({ status: 'error', results: [] });
    } finally {
      finishMeasurement();
    }
  },

  toggleSelection: async (client, id) => {
    const { buildId, selected } = get();
    if (!buildId) {
      return;
    }
    const key = grobIdKey(id);
    const nextSelected = new Map(selected);
    if (nextSelected.has(key)) {
      nextSelected.delete(key);
      set({ selected: nextSelected });
      return;
    }
    nextSelected.set(key, id);
    set({ selected: nextSelected });

    const finishMeasurement = beginPerformanceMeasurement('grob-detail');
    const detail = await inspectGrob(client, buildId, id).finally(finishMeasurement);
    if (!detail) {
      return;
    }
    // Re-read `selected`/`details` rather than closing over the values captured before the
    // `await`: a rapid second toggle (deselecting this same grob before this request resolved)
    // must not resurrect a detail entry for a grob the user already deselected.
    const current = get();
    if (!current.selected.has(key)) {
      return;
    }
    const nextDetails = new Map(current.details);
    nextDetails.set(key, detail);
    set({ details: nextDetails });
  },

  revealGrob: async (client, buildId, id) => {
    if (get().buildId !== buildId) {
      // Clears the previous build's results/selection — see `setBuildId`'s own comment for why a
      // `GrobIdDto` from one manifest is not comparable to another's. `GrobInspectorPanel`'s own
      // query effect re-runs off this same store field, so the results table refills itself.
      get().setBuildId(buildId);
    }
    if (get().selected.has(grobIdKey(id))) {
      return;
    }
    await get().toggleSelection(client, id);
  },

  clearSelection: () => {
    set({ selected: new Map(), details: new Map() });
  },
}));
