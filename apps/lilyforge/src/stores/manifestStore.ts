// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The structured `lilyforge.toml` editor's state.
 *
 * # Losslessness is the backend's guarantee, and this store's obligation
 *
 * `manifest/write` re-reads the file, applies each field through the manifest's own setters and
 * merges through `toml_edit`, so comments, key order and forward-compatible keys survive. What this
 * store must not do is defeat that: it sends the **whole `ManifestDto`** it read, with the user's
 * edits applied, and never a reduced object assembled from the form's own fields. A DTO missing a
 * key the file had would tell the backend to remove it.
 *
 * # One conflict model with the editor
 *
 * `base-text` is the exact file text the structured view was built from. A write whose base no
 * longer matches disk is refused rather than applied, which is the same rule an editor buffer
 * already follows for an external change — the "structured and raw edits share one file
 * watcher/conflict/undo model" is that rule, not a second mechanism. Raw editing is the ordinary
 * editor: `lilyforge.toml` opens as a file like any other, so the watcher, the conflict dialog and
 * Monaco's undo stack are the ones already there.
 */

import { create } from 'zustand';
import type { manifestReadResult, manifestWrite, manifestWriteResult } from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { log } from '../log.js';

export type Manifest = manifestReadResult.ManifestDto;
export type ManifestEntry = manifestReadResult.ManifestEntryDto;
export type ProfileSpec = manifestReadResult.ProfileSpecDto;
export type ManifestRead = manifestReadResult.ManifestReadResultDto;

export interface ManifestStore {
  isOpen: boolean;
  status: 'idle' | 'loading' | 'loaded' | 'saving' | 'error';
  /** What the file said when this view was built. Never mutated — it is the conflict base and the
   * thing "Discard changes" returns to. */
  loaded: ManifestRead | null;
  /** The edited copy. `null` before a load. */
  draft: Manifest | null;
  /** Set when a write was refused because the file changed underneath. Cleared by re-reading. */
  conflict: boolean;
  error: BridgeRequestError | null;

  open: (client: BridgeClient) => Promise<void>;
  close: () => void;
  load: (client: BridgeClient) => Promise<void>;
  /** Apply a partial change to the draft. Only the named keys change; every other key the file had
   * travels back unchanged, which is what keeps the write lossless. */
  edit: (change: Partial<Manifest>) => void;
  discard: () => void;
  save: (client: BridgeClient) => Promise<boolean>;
  reset: () => void;
}

/** Whether the draft differs from what was read. Compared by value: the form rebuilds arrays on
 * every keystroke, so reference equality would call an untouched manifest dirty. */
export function isDirty(store: Pick<ManifestStore, 'loaded' | 'draft'>): boolean {
  if (!store.loaded || !store.draft) {
    return false;
  }
  return JSON.stringify(store.loaded.manifest) !== JSON.stringify(store.draft);
}

export const useManifestStore = create<ManifestStore>((set, get) => ({
  isOpen: false,
  status: 'idle',
  loaded: null,
  draft: null,
  conflict: false,
  error: null,

  open: async (client) => {
    set({ isOpen: true });
    await get().load(client);
  },

  close: () => {
    set({ isOpen: false });
  },

  load: async (client) => {
    set({ status: 'loading', error: null, conflict: false });
    try {
      const result = await client.request<undefined, ManifestRead>('manifest/read', undefined);
      set({
        status: 'loaded',
        loaded: result,
        // A structured copy, so editing the draft cannot mutate the conflict base.
        draft: JSON.parse(JSON.stringify(result.manifest)) as Manifest,
      });
    } catch (error: unknown) {
      log.error('manifest', 'could not read the manifest', error);
      set({
        status: 'error',
        loaded: null,
        draft: null,
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },

  edit: (change) => {
    const draft = get().draft;
    if (!draft) {
      return;
    }
    set({ draft: { ...draft, ...change } });
  },

  discard: () => {
    const loaded = get().loaded;
    set({ draft: loaded ? (JSON.parse(JSON.stringify(loaded.manifest)) as Manifest) : null });
  },

  save: async (client) => {
    const { loaded, draft } = get();
    if (!loaded || !draft) {
      return false;
    }
    set({ status: 'saving', error: null });
    try {
      const result = await client.request<
        manifestWrite.ManifestWriteParamsDto,
        manifestWriteResult.ManifestWriteResultDto
      >('manifest/write', { manifest: draft, 'base-text': loaded.text });
      // The answer is the file re-read and re-validated, never the input echoed back — so the view
      // now shows what is actually on disk, including anything the backend normalised.
      set({
        status: 'loaded',
        loaded: result.result,
        draft: JSON.parse(JSON.stringify(result.result.manifest)) as Manifest,
        conflict: false,
      });
      return true;
    } catch (error: unknown) {
      const refused = error instanceof BridgeRequestError;
      // A refusal because the file moved under us is not a failure to report as one: it is the
      // conflict model working, and the answer is to re-read.
      log.warn('manifest', 'the manifest write was refused', error);
      set({
        status: 'loaded',
        conflict: refused && /chang|conflict|stale/i.test(error.message),
        error: refused ? error : null,
      });
      return false;
    }
  },

  reset: () => {
    set({ isOpen: false, status: 'idle', loaded: null, draft: null, conflict: false, error: null });
  },
}));
