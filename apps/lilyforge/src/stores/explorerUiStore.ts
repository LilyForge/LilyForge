// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What the Project Explorer has been asked to do from outside itself.
 *
 * # Why a store rather than props
 *
 * A `Command`'s `run()` has no hook context to open a dialog from — the same constraint
 * `settingsUiStore` and `trustConfirmationStore` already solve this way, and for the same reason.
 * A file must be movable "by drag-and-drop **and** by an
 * explicit command", and the command has to reach the Explorer's own move dialog rather than build
 * a second one.
 *
 * # `revealPath` is the other half
 *
 * The design asks for *reveal current file in Project Explorer* — the navigation action, not the
 * operating-system one. It is here rather than in the navigation module because what it does is
 * select a row in this panel, which only this panel can do.
 */

import { create } from 'zustand';

export interface ExplorerUiStore {
  /** The absolute path whose move dialog should open, or `null`. Cleared by the Explorer once it
   * has opened the dialog, so a second request for the same file opens it again. */
  moveRequest: string | null;
  /** The absolute path to select and scroll to in the tree, or `null`. */
  revealRequest: string | null;
  requestMove: (path: string) => void;
  requestReveal: (path: string) => void;
  clearMoveRequest: () => void;
  clearRevealRequest: () => void;
}

export const useExplorerUiStore = create<ExplorerUiStore>((set) => ({
  moveRequest: null,
  revealRequest: null,
  requestMove: (path) => { set({ moveRequest: path }); },
  requestReveal: (path) => { set({ revealRequest: path }); },
  clearMoveRequest: () => { set({ moveRequest: null }); },
  clearRevealRequest: () => { set({ revealRequest: null }); },
}));
