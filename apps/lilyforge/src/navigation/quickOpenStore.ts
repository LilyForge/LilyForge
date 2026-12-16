// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which of Quick Open's two modes is showing, and whether it is open at all.
 *
 * Its own tiny store for the reason `settingsUiStore.ts` gives: a `Command.run()` has no hook
 * context, and `navigation.quickOpen` / `navigation.goToSymbol` both have to open the same dialog
 * in different modes from outside any component.
 *
 * One dialog, two modes, rather than two dialogs: the surfaces are identical (a query field over a
 * ranked list, keyboard-driven), the user switches between them constantly, and having `@` in the
 * query switch modes — the convention every editor with a Quick Open has settled on — only works
 * if there is one query field to type it into.
 */

import { create } from 'zustand';

export type QuickOpenMode = 'file' | 'symbol' | 'recent';

export interface QuickOpenStore {
  isOpen: boolean;
  mode: QuickOpenMode;
  open: (mode: QuickOpenMode) => void;
  setMode: (mode: QuickOpenMode) => void;
  close: () => void;
}

export const useQuickOpenStore = create<QuickOpenStore>((set) => ({
  isOpen: false,
  mode: 'file',
  open: (mode) => { set({ isOpen: true, mode }); },
  setMode: (mode) => { set({ mode }); },
  close: () => { set({ isOpen: false }); },
}));
