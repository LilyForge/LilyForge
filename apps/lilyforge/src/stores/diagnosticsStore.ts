// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The live-analysis half of the Problems panel's merged diagnostic stream:
 * every `textDocument/publishDiagnostics` `lilyls` has
 * sent, by document URI. Populated from the exact same notification
 * `editor/lsp/diagnostics.ts::applyPublishedDiagnostics` turns into Monaco markers — "one source
 * of diagnostic truth, two presentations" (the words) — never a second subscription with
 * its own idea of what changed.
 *
 * The other half — a build's own diagnostics — is not duplicated in here: `useBuildStore`'s
 * `history[0]?.outcome.diagnostics` already holds it, and the Problems panel reads both stores and
 * merges them at render time (a presentation concern, not a second domain decision).
 */

import { create } from 'zustand';
import type * as lsp from 'vscode-languageserver-protocol';

export interface DiagnosticsStore {
  /** Diagnostics currently published for each open document, by URI. A URI absent here has never
   * been published for, not necessarily "no problems" — `lilyls` only publishes on change. */
  byUri: Record<string, lsp.Diagnostic[]>;
  setForUri: (uri: string, diagnostics: lsp.Diagnostic[]) => void;
  /** Discard every retained diagnostic ("clear
   * or re-scope stale diagnostics" on a project switch/close) — every URI here names a document
   * under the *previous* project's root, and `lilyls`'s own workspace reset
   * (`LspClient.resetWorkspace`) never re-publishes an "all clear" for documents it no longer has
   * open, so this store has to clear itself rather than wait for one. */
  clear: () => void;
}

export const useDiagnosticsStore = create<DiagnosticsStore>((set) => ({
  byUri: {},
  setForUri: (uri, diagnostics) => {
    set((state) => ({ byUri: { ...state.byUri, [uri]: diagnostics } }));
  },
  clear: () => {
    set({ byUri: {} });
  },
}));
