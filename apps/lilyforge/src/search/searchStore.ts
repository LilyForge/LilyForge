// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The workspace search/replace panel's own client-side state. Holds exactly the bridge/`ls`-DTO shapes `ls/workspace-search`/`project/replace-in-files`
 * produce, plus the query/filters/replacement text a user typed — never a computed decision about
 * what a match means.
 */

import { create } from 'zustand';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import type { WorkspaceSearchMatch } from '../editor/lsp/LspClient.js';
import { searchWorkspace, replaceMatches, undoReplace } from './searchActions.js';
import { CancellationTokenSource } from 'vscode-jsonrpc/browser';
import { beginPerformanceMeasurement } from '../performance.js';

let searchGeneration = 0;
let workspaceGeneration = 0;
let activeSearch: CancellationTokenSource | undefined;

export type SearchStatus = 'idle' | 'searching' | 'loaded' | 'error';
export type ReplaceStatus = 'idle' | 'applying' | 'applied' | 'error';
export type UndoStatus = 'idle' | 'undoing' | 'undone' | 'error';

export interface SearchState {
  query: string;
  isRegex: boolean;
  caseSensitive: boolean;
  replacement: string;

  status: SearchStatus;
  matches: WorkspaceSearchMatch[];
  truncated: boolean;
  searchError: string | null;

  replaceStatus: ReplaceStatus;
  filesChanged: string[];

  undoStatus: UndoStatus;
  operationError: string | null;

  setQuery: (query: string) => void;
  setIsRegex: (isRegex: boolean) => void;
  setCaseSensitive: (caseSensitive: boolean) => void;
  setReplacement: (replacement: string) => void;

  runSearch: (lsp: LspClient) => Promise<void>;
  clear: () => void;
  applyReplace: (client: BridgeClient) => Promise<void>;
  undo: (client: BridgeClient) => Promise<void>;
}

export const useSearchStore = create<SearchState>((set, get) => ({
  query: '',
  isRegex: false,
  caseSensitive: false,
  replacement: '',

  status: 'idle',
  matches: [],
  truncated: false,
  searchError: null,

  replaceStatus: 'idle',
  filesChanged: [],

  undoStatus: 'idle',
  operationError: null,

  setQuery: (query) => {
    activeSearch?.cancel();
    searchGeneration += 1;
    set({ query, status: 'idle', matches: [], searchError: null });
  },
  setIsRegex: (isRegex) => {
    activeSearch?.cancel();
    searchGeneration += 1;
    set({ isRegex, status: 'idle', matches: [], searchError: null });
  },
  setCaseSensitive: (caseSensitive) => {
    activeSearch?.cancel();
    searchGeneration += 1;
    set({ caseSensitive, status: 'idle', matches: [], searchError: null });
  },
  setReplacement: (replacement) => {
    set({ replacement });
  },

  runSearch: async (lsp) => {
    if (get().replaceStatus === 'applying' || get().undoStatus === 'undoing') return;
    const finishMeasurement = beginPerformanceMeasurement('workspace-search');
    activeSearch?.cancel();
    activeSearch?.dispose();
    const generation = ++searchGeneration;
    const cancellation = new CancellationTokenSource();
    activeSearch = cancellation;
    const { query, isRegex, caseSensitive } = get();
    if (!query) {
      set({ status: 'idle', matches: [], truncated: false, searchError: null });
      cancellation.dispose();
      if (generation === searchGeneration) {
        activeSearch = undefined;
      }
      finishMeasurement();
      return;
    }
    set({ status: 'searching', replaceStatus: 'idle', undoStatus: 'idle' });
    try {
      const result = await searchWorkspace(lsp, query, { isRegex, caseSensitive }, cancellation.token);
      if (generation !== searchGeneration) {
        return;
      }
      set({
        status: 'loaded',
        matches: result.matches,
        truncated: result.truncated,
        searchError: result.error ?? null,
      });
    } catch {
      if (generation === searchGeneration) {
        set({ status: 'error', matches: [], truncated: false, searchError: null });
      }
    } finally {
      cancellation.dispose();
      if (generation === searchGeneration) {
        activeSearch = undefined;
      }
      finishMeasurement();
    }
  },

  clear: () => {
    activeSearch?.cancel();
    activeSearch?.dispose();
    activeSearch = undefined;
    searchGeneration += 1;
    workspaceGeneration += 1;
    set({
      query: '',
      replacement: '',
      status: 'idle',
      matches: [],
      truncated: false,
      searchError: null,
      replaceStatus: 'idle',
      filesChanged: [],
      undoStatus: 'idle',
      operationError: null,
    });
  },

  applyReplace: async (client) => {
    const { matches, replacement } = get();
    if (matches.length === 0 || get().status === 'searching' || get().replaceStatus === 'applying' || get().undoStatus === 'undoing') {
      return;
    }
    const generation = workspaceGeneration;
    set({ replaceStatus: 'applying', operationError: null });
    try {
      const filesChanged = await replaceMatches(client, matches, replacement);
      if (generation !== workspaceGeneration) return;
      set({ replaceStatus: 'applied', filesChanged, undoStatus: 'idle', matches: [] });
    } catch (error: unknown) {
      if (generation !== workspaceGeneration) return;
      set({ replaceStatus: 'error', operationError: error instanceof Error ? error.message : String(error) });
    }
  },

  undo: async (client) => {
    if (get().replaceStatus === 'applying' || get().undoStatus === 'undoing') return;
    const generation = workspaceGeneration;
    set({ undoStatus: 'undoing', operationError: null });
    try {
      await undoReplace(client);
      if (generation !== workspaceGeneration) return;
      set({ undoStatus: 'undone', replaceStatus: 'idle', filesChanged: [] });
    } catch (error: unknown) {
      if (generation !== workspaceGeneration) return;
      set({ undoStatus: 'error', operationError: error instanceof Error ? error.message : String(error) });
    }
  },
}));
