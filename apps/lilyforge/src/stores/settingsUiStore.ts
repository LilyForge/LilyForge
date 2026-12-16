// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Whether the Settings dialog is open. Its own tiny
 * store, not folded into `settingsStore.ts`: that store holds the resolved `SettingsDto` (a
 * bridge-DTO shape); this is UI-only state a `Command.run()` needs to flip from outside any
 * component (`commands/registerDefaultCommands.ts`'s `settings.open`), the same reason
 * `bridge/currentClient.ts` exists.
 */

import { create } from 'zustand';

export interface SettingsUiStore {
  isOpen: boolean;
  open: () => void;
  close: () => void;
}

export const useSettingsUiStore = create<SettingsUiStore>((set) => ({
  isOpen: false,
  open: () => { set({ isOpen: true }); },
  close: () => { set({ isOpen: false }); },
}));
