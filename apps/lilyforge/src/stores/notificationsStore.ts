// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Non-invasive notifications, a history centre, and copyable error dialogs.
 * One store for all three: a toast is `toasts`, the
 * same item also lands in `history` immediately (a completed toast is still "available in a
 * persistent list", per the design), and `detail` — present only for a genuine failure, never a
 * build-with-warnings (EH-3/`docs/BUILDS.md`'s own exit-code distinction) — is what a copyable
 * error dialog renders in full.
 */

import { create } from 'zustand';

export type NotificationLevel = 'info' | 'warning' | 'error';

/**
 * One thing a notification offers to do about itself.
 *
 * A **registered command id**, never a callback. Three consequences, all of them the reason it is
 * modelled this way: a notification stays a plain data object, so it can sit in `history` for the
 * rest of the session and its action still works; the action is the same one the Command Palette
 * and the keybinding editor already expose, so it cannot drift from them; and it is reachable from
 * the keyboard for free, because it renders as an ordinary button running an ordinary command.
 *
 * Before this, `NotificationItem` was `id`/`level`/`title`/`message`/`detail`/`createdAt` — text
 * only — so **no failure anywhere in the application could route a user to the thing that would fix
 * it**. A build that failed for want of a LilyPond said so and stopped there.
 */
export interface NotificationAction {
  /** A registered command id, e.g. `toolchain.manage`. A command that is not registered is not
   * rendered, so a notification never offers a button that does nothing. */
  commandId: string;
  /** The button's label. Falls back to the command's own label when omitted. */
  label?: string;
}

export interface NotificationItem {
  id: string;
  level: NotificationLevel;
  title: string;
  message?: string;
  /** The complete error chain, for a copyable error dialog — only ever set for a genuine
   * failure, never for an informational or warning-only notification. */
  detail?: string;
  /** What to do about it. Rendered in the toast *and* in notification history, so an action
   * survives the toast being dismissed — which is exactly when a user goes looking for it. */
  actions?: NotificationAction[];
  createdAt: number;
}

export interface NotificationsStore {
  /** Currently visible toasts — non-invasive, never blocking interaction. */
  toasts: NotificationItem[];
  /** Every notification this session has raised, most recent first. */
  history: NotificationItem[];
  push: (input: Omit<NotificationItem, 'id' | 'createdAt'>) => string;
  dismissToast: (id: string) => void;
  clearHistory: () => void;
}

let nextId = 1;

export const useNotificationsStore = create<NotificationsStore>((set) => ({
  toasts: [],
  history: [],
  push: (input) => {
    const item: NotificationItem = { ...input, id: String(nextId++), createdAt: Date.now() };
    set((state) => ({ toasts: [...state.toasts, item], history: [item, ...state.history] }));
    return item.id;
  },
  dismissToast: (id) => {
    set((state) => ({ toasts: state.toasts.filter((toast) => toast.id !== id) }));
  },
  clearHistory: () => {
    set({ history: [] });
  },
}));
