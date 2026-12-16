// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What this project has produced, and what state each output is in.
 *
 * # Backed by build outcomes, never by a directory scan
 *
 * `artifact/list` answers from **this session's build history**, which is what lets a row say which
 * target, profile and LilyPond produced it and whether a later build has superseded it. A frontend
 * scan of the output directory could say none of those things — it would see files and have to
 * guess — which is exactly what the design forbids. That also means the frontend never learns an absolute
 * path: a row carries an opaque handle, and every native action names the handle.
 *
 * # Filters live here, not in the panel
 *
 * Three surfaces read the same answer — the Artifact Manager's table, its Clean confirmation, and
 * the status line's totals — and a filter that lived in component state would be a second source of
 * truth for what "the artifacts" means the moment any of them re-rendered independently.
 */

import { create } from 'zustand';
import type { artifactClean, artifactCleanResult, artifactList, artifactListResult } from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { log } from '../log.js';

export type ArtifactRecord = artifactListResult.ArtifactRecordDto;

/** `null` means "every one" for both filters — a value the DTO spells as an absent field. */
export interface ArtifactFilters {
  targetId: string | null;
  format: string | null;
  includeSuperseded: boolean;
}

export interface ArtifactStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  artifacts: ArtifactRecord[];
  /** How many matched before `limit` truncated the list — so the panel can say "showing 50 of
   * 320" rather than silently presenting a truncated list as the whole answer. */
  total: number;
  /** The project's output directory, named by the backend so a Clean confirmation can say exactly
   * what it is about to empty. */
  outputDir: string | null;
  error: BridgeRequestError | null;
  filters: ArtifactFilters;

  load: (client: BridgeClient) => Promise<void>;
  setFilters: (filters: Partial<ArtifactFilters>) => void;
  /**
   * `artifact/clean`. Always call once with `apply: false` first: the backend's own contract is
   * that the first call previews, and a confirmation dialog with nothing concrete in it is not a
   * confirmation.
   */
  clean: (
    client: BridgeClient,
    params: artifactClean.ArtifactCleanParamsDto,
  ) => Promise<artifactCleanResult.ArtifactCleanResultDto | null>;
  /** A project switch or close: every handle named an artifact of the project that just closed. */
  reset: () => void;
}

/** How many rows the panel asks for. The table virtualises, and `total` reports what was cut. */
const PAGE_SIZE = 200;

const NO_FILTERS: ArtifactFilters = { targetId: null, format: null, includeSuperseded: false };

export const useArtifactStore = create<ArtifactStore>((set, get) => ({
  status: 'idle',
  artifacts: [],
  total: 0,
  outputDir: null,
  error: null,
  filters: NO_FILTERS,

  load: async (client) => {
    set({ status: 'loading', error: null });
    const { targetId, format, includeSuperseded } = get().filters;
    try {
      const result = await client.request<
        artifactList.ArtifactListParamsDto,
        artifactListResult.ArtifactListDto
      >('artifact/list', {
        'target-id': targetId,
        format,
        'include-superseded': includeSuperseded,
        limit: PAGE_SIZE,
      });
      set({
        status: 'loaded',
        artifacts: result.artifacts,
        total: result.total,
        outputDir: result['output-dir'] ?? null,
      });
    } catch (error: unknown) {
      log.error('artifacts', 'could not list artifacts', error);
      set({
        status: 'error',
        artifacts: [],
        total: 0,
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  setFilters: (filters) => {
    set({ filters: { ...get().filters, ...filters } });
  },

  clean: async (client, params) => {
    try {
      return await client.request<
        artifactClean.ArtifactCleanParamsDto,
        artifactCleanResult.ArtifactCleanResultDto
      >('artifact/clean', params);
    } catch (error: unknown) {
      log.error('artifacts', 'could not clean the output directory', error);
      set({ error: error instanceof BridgeRequestError ? error : null });
      return null;
    }
  },

  reset: () => {
    set({ status: 'idle', artifacts: [], total: 0, outputDir: null, error: null, filters: NO_FILTERS });
  },
}));
