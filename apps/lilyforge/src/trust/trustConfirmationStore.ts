// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one `TrustConfirmation` flow every trust-gated
 * bridge method shares — `build/run` (the Grob Inspector's own
 * instrumented rebuild) and `trace/eval` (the Scheme console). It is reused everywhere a trust gate
 * exists rather than invented per panel, so no call site sends `trust: true` without asking.
 *
 * A Promise-based store, not `project/projectLifecycle.ts`'s own "stash a fixed action, re-derive
 * it on confirm" pattern: that pattern fits project open/close's two known actions, but a trust
 * gate must resume an arbitrary caller's own retried request (a build with whatever params the
 * caller already built, a Scheme expression, a breakpoint spec) — see {@link withTrustConfirmation}.
 */

import { create } from 'zustand';

interface PendingTrustConfirmation {
  /** A short, human-readable description of the action being confirmed, e.g. "Building this
   * project" or "Evaluating this expression" — interpolated into the dialog's own message. */
  reason: string;
  resolve: (confirmed: boolean) => void;
}

interface TrustConfirmationStore {
  pending: PendingTrustConfirmation | null;
  /** Show the dialog and resolve once the user answers. Only one confirmation is shown at a time;
   * a second call while one is already pending replaces it (the same "last request wins" policy
   * `project/projectLifecycle.ts`'s own `request` uses) — a trust gate is not something a user
   * needs queued, since confirming or cancelling the first answers the second identically. */
  request: (reason: string) => Promise<boolean>;
  /** Answer the pending confirmation, if there is one; a harmless no-op otherwise. */
  respond: (confirmed: boolean) => void;
}

export const useTrustConfirmationStore = create<TrustConfirmationStore>((set, get) => ({
  pending: null,

  request: (reason) =>
    new Promise<boolean>((resolve) => {
      set({ pending: { reason, resolve } });
    }),

  respond: (confirmed) => {
    const { pending } = get();
    if (!pending) {
      return;
    }
    set({ pending: null });
    pending.resolve(confirmed);
  },
}));
