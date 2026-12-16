// SPDX-License-Identifier: GPL-3.0-or-later

/** Thin UI state over the Rust-owned snippet registry. */

import { create } from 'zustand';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import type {
  snippetList,
  snippetListResult,
  snippetMutation,
  snippetMutationResult,
  snippetValidate,
  snippetValidateResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

export type SnippetDefinition = snippetListResult.SnippetDefinitionDto;
export type SnippetDraft = snippetMutation.SnippetDto;
export type SnippetScope = snippetListResult.SnippetScopeDto;

export interface SnippetStore {
  status: 'idle' | 'loading' | 'ready' | 'error';
  list: snippetListResult.SnippetListResultDto;
  error: BridgeRequestError | null;
  managerOpen: boolean;
  quickInsertOpen: boolean;
  openManager: () => void;
  closeManager: () => void;
  openQuickInsert: () => void;
  closeQuickInsert: () => void;
  load: (client: BridgeClient, params?: snippetList.SnippetListParamsDto) => Promise<void>;
  validate: (
    client: BridgeClient,
    snippet: SnippetDraft,
  ) => Promise<snippetValidateResult.SnippetValidateResultDto>;
  mutate: (
    client: BridgeClient,
    mutation: snippetMutation.SnippetMutationDto,
  ) => Promise<snippetMutationResult.SnippetMutationResultDto>;
}

const EMPTY_LIST: snippetListResult.SnippetListResultDto = { snippets: [], recoveries: [] };

export const useSnippetStore = create<SnippetStore>((set) => ({
  status: 'idle',
  list: EMPTY_LIST,
  error: null,
  managerOpen: false,
  quickInsertOpen: false,
  openManager: () => { set({ managerOpen: true }); },
  closeManager: () => { set({ managerOpen: false }); },
  openQuickInsert: () => { set({ quickInsertOpen: true }); },
  closeQuickInsert: () => { set({ quickInsertOpen: false }); },
  load: async (client, params = {}) => {
    set({ status: 'loading', error: null });
    try {
      const list = await client.request<
        snippetList.SnippetListParamsDto,
        snippetListResult.SnippetListResultDto
      >('snippets/list', params);
      set({ status: 'ready', list, error: null });
    } catch (error) {
      set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
      throw error;
    }
  },
  validate: async (client, snippet) => client.request<
    snippetValidate.SnippetValidateParamsDto,
    snippetValidateResult.SnippetValidateResultDto
  >('snippets/validate', { snippet }),
  mutate: async (client, mutation) => {
    set({ status: 'loading', error: null });
    try {
      const result = await client.request<
        snippetMutation.SnippetMutationDto,
        snippetMutationResult.SnippetMutationResultDto
      >('snippets/mutate', mutation);
      set({ status: 'ready', list: result.list, error: null });
      return result;
    } catch (error) {
      set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
      throw error;
    }
  },
}));

/** Effective enabled definitions used by Monaco completion and Quick Insert. */
export function insertableSnippets(): SnippetDefinition[] {
  return useSnippetStore
    .getState()
    .list.snippets.filter((definition) => definition.effective && definition.snippet.enabled);
}

/**
 * How many results a snippet surface renders at once. A scope file may hold 10,000 snippets, and
 * the authoring tools budgets search and open at 100 ms: rendering every match unvirtualised would spend
 * that budget in layout alone. The rest stays one refinement away, and the surface says how many.
 */
export const SNIPPET_DISPLAY_LIMIT = 200;

/** The first [`SNIPPET_DISPLAY_LIMIT`] of `items`, and how many more there are. */
export function snippetDisplayWindow<T>(items: readonly T[]): { shown: readonly T[]; hidden: number } {
  return items.length <= SNIPPET_DISPLAY_LIMIT
    ? { shown: items, hidden: 0 }
    : { shown: items.slice(0, SNIPPET_DISPLAY_LIMIT), hidden: items.length - SNIPPET_DISPLAY_LIMIT };
}
