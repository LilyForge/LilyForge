// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

interface OpenRecentUiState {
  isOpen: boolean;
  open: () => void;
  close: () => void;
}

let listeners: ((state: boolean) => void)[] = [];
let isOpenState = false;

/** A plain module-level store, not `zustand`: this dialog's only state is "open or not," raised
 * from `registerProjectCommands.ts` (a command's `run()` has no hook context, per that module's
 * own doc) and consumed by exactly one mounted component — `zustand`'s extra machinery buys
 * nothing here that a one-field pub/sub does not already give more simply. */
export const openRecentUi: OpenRecentUiState = {
  get isOpen() {
    return isOpenState;
  },
  open: () => {
    isOpenState = true;
    for (const listener of listeners) listener(true);
  },
  close: () => {
    isOpenState = false;
    for (const listener of listeners) listener(false);
  },
};

export function useOpenRecentUi(): boolean {
  const [isOpen, setIsOpen] = useState(isOpenState);
  useEffect(() => {
    listeners.push(setIsOpen);
    return () => {
      listeners = listeners.filter((listener) => listener !== setIsOpen);
    };
  }, []);
  return isOpen;
}
