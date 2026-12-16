// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The version-matched builtin catalogue, as the IDE browses it.
 *
 * # Version-aware, not merely version-stamped
 *
 * Every answer says which LilyPond release it describes and whether that is the release asked for
 * (`exact-version`). A catalogue that silently answered from whichever database happened to be
 * embedded would be worse than none: a user reading a default value would have no way to know it
 * belongs to a different LilyPond than the one their score builds with. So both facts are held
 * here and both are shown.
 *
 * # Nothing here is a list of grob names
 *
 * The whole point is that this knowledge comes from the installed database
 * through `catalog/search`/`catalog/entry`, never from a hard-coded frontend table. There is no
 * array of property names anywhere in this module, and there must not be.
 */

import { create } from 'zustand';
import type { catalogEntry, catalogEntryResult, catalogSearch, catalogSearchResult } from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { log } from '../log.js';

export type CatalogKind = catalogSearch.CatalogKindDto;
export type CatalogEntry = catalogSearchResult.CatalogEntryDto;

/** Which entry the detail pane is showing. `null` before anything is selected. */
export interface CatalogSelection {
  kind: CatalogKind;
  name: string;
}

export interface CatalogStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  /** What was typed. */
  text: string;
  /** `null` is "every kind". */
  kind: CatalogKind | null;
  /** Restrict properties to the ones one grob accepts — the "click from a selected grob to its
   * supported property catalog", and the completion source for the property fields. */
  grob: string | null;
  entries: CatalogEntry[];
  /** How many matched before `limit` truncated, so the panel can say "showing 50 of 812". */
  total: number;
  /** The release the last answer described, and whether it is the one asked for. */
  version: string;
  exactVersion: boolean;
  selection: CatalogSelection | null;
  detail: catalogEntryResult.CatalogEntryResultDto | null;
  error: BridgeRequestError | null;

  setQuery: (query: { text?: string; kind?: CatalogKind | null; grob?: string | null }) => void;
  search: (client: BridgeClient) => Promise<void>;
  select: (client: BridgeClient, selection: CatalogSelection | null) => Promise<void>;
  reset: () => void;
}

/** How many rows the panel shows at once. The list is long — a LilyPond release has hundreds of
 * properties — and `total` reports what was cut rather than presenting a slice as the whole. */
const LIMIT = 100;

export const useCatalogStore = create<CatalogStore>((set, get) => ({
  status: 'idle',
  text: '',
  kind: null,
  grob: null,
  entries: [],
  total: 0,
  version: '',
  exactVersion: true,
  selection: null,
  detail: null,
  error: null,

  setQuery: (query) => {
    set({
      text: query.text ?? get().text,
      kind: query.kind === undefined ? get().kind : query.kind,
      grob: query.grob === undefined ? get().grob : query.grob,
    });
  },

  search: async (client) => {
    const { text, kind, grob } = get();
    set({ status: 'loading', error: null });
    try {
      const result = await client.request<
        catalogSearch.CatalogSearchParamsDto,
        catalogSearchResult.CatalogSearchResultDto
      >('catalog/search', { text, kind, grob, limit: LIMIT });
      set({
        status: 'loaded',
        entries: result.entries,
        total: result.total,
        version: result.version,
        exactVersion: result['exact-version'],
      });
    } catch (error: unknown) {
      log.error('catalog', 'catalog search failed', error);
      set({
        status: 'error',
        entries: [],
        total: 0,
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  select: async (client, selection) => {
    set({ selection, detail: null });
    if (!selection) {
      return;
    }
    try {
      const detail = await client.request<
        catalogEntry.CatalogEntryParamsDto,
        catalogEntryResult.CatalogEntryResultDto
      >('catalog/entry', { kind: selection.kind, name: selection.name });
      // Re-read the selection rather than closing over the one captured before the await: a second
      // click while this was in flight must not overwrite the newer entry with the older answer.
      if (
        get().selection?.name === selection.name &&
        get().selection?.kind === selection.kind
      ) {
        set({ detail, version: detail.version, exactVersion: detail['exact-version'] });
      }
    } catch (error: unknown) {
      log.error('catalog', `could not describe ${selection.name}`, error);
      set({ error: error instanceof BridgeRequestError ? error : null });
    }
  },

  reset: () => {
    set({
      status: 'idle',
      text: '',
      kind: null,
      grob: null,
      entries: [],
      total: 0,
      selection: null,
      detail: null,
      error: null,
    });
  },
}));
