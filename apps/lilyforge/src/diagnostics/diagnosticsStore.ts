// SPDX-License-Identifier: GPL-3.0-or-later

/** Whether the Export Diagnostic Report dialog is open. */

import { create } from 'zustand';

interface DiagnosticsUiStore {
  open: boolean;
  show: () => void;
  close: () => void;
}

export const useDiagnosticsUiStore = create<DiagnosticsUiStore>((set) => ({
  open: false,
  show: () => {
    set({ open: true });
  },
  close: () => {
    set({ open: false });
  },
}));
