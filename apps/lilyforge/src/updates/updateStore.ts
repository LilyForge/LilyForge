// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The update dialog's state: one check, one offer, one install at a time.
 *
 * The store never decides to check or install on its own. `check` runs when the user asks or when
 * the start-up check is enabled; `install` only for the version the user was shown.
 */

import { create } from 'zustand';

import {
  cancelUpdate,
  checkForUpdate,
  installUpdate,
  listenForUpdateProgress,
  type UpdateChannel,
  type UpdateOffer,
  type UpdateProgress,
} from '../bridge/updater.js';

export type UpdatePhase =
  | { kind: 'idle' }
  | { kind: 'checking' }
  | { kind: 'current' }
  | { kind: 'offer'; offer: UpdateOffer }
  | { kind: 'downloading'; offer: UpdateOffer; progress: UpdateProgress | null }
  | { kind: 'installed'; offer: UpdateOffer }
  | { kind: 'failed'; message: string; offer: UpdateOffer | null };

export interface UpdateStore {
  open: boolean;
  phase: UpdatePhase;
  /** Open the dialog and check `channel`. */
  showAndCheck: (channel: UpdateChannel) => Promise<void>;
  /** Check without opening the dialog; resolves to the offer, if any. */
  check: (channel: UpdateChannel) => Promise<UpdateOffer | null>;
  /** Install the offer currently shown. */
  install: () => Promise<void>;
  cancel: () => Promise<void>;
  close: () => void;
}

function describe(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

export const useUpdateStore = create<UpdateStore>((set, get) => ({
  open: false,
  phase: { kind: 'idle' },

  showAndCheck: async (channel) => {
    set({ open: true });
    await get().check(channel);
  },

  check: async (channel) => {
    const phase = get().phase.kind;
    if (phase === 'checking' || phase === 'downloading') {
      return null;
    }
    set({ phase: { kind: 'checking' } });
    try {
      const offer = await checkForUpdate(channel);
      set({ phase: offer ? { kind: 'offer', offer } : { kind: 'current' } });
      return offer;
    } catch (error) {
      set({ phase: { kind: 'failed', message: describe(error), offer: null } });
      return null;
    }
  },

  install: async () => {
    const phase = get().phase;
    if (phase.kind !== 'offer' && !(phase.kind === 'failed' && phase.offer)) {
      return;
    }
    const offer = phase.offer;
    if (!offer) {
      return;
    }
    set({ phase: { kind: 'downloading', offer, progress: null } });
    const unlisten = await listenForUpdateProgress((progress) => {
      const current = get().phase;
      if (current.kind === 'downloading') {
        set({ phase: { ...current, progress } });
      }
    });
    try {
      await installUpdate(offer.version);
      set({ phase: { kind: 'installed', offer } });
    } catch (error) {
      set({ phase: { kind: 'failed', message: describe(error), offer } });
    } finally {
      unlisten();
    }
  },

  cancel: async () => {
    if (get().phase.kind === 'downloading') {
      await cancelUpdate();
    }
  },

  close: () => {
    // A running download keeps going in the background; closing only hides it.
    const phase = get().phase.kind;
    set({ open: false, ...(phase === 'downloading' ? {} : { phase: { kind: 'idle' } }) });
  },
}));
