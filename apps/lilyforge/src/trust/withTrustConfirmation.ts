// SPDX-License-Identifier: GPL-3.0-or-later

import { isTrustRefusal } from './isTrustRefusal.js';
import { useTrustConfirmationStore } from './trustConfirmationStore.js';

/**
 * Run `attempt(false)` first; on the specific "not trusted" refusal
 * ({@link isTrustRefusal}), show the shared `TrustConfirmationDialog` and, if the user confirms,
 * retry as `attempt(true)`. If the user cancels, the original refusal is rethrown — the caller
 * sees the same error it would have without this wrapper, just after giving the user a chance to
 * proceed instead.
 *
 * `attempt` takes the trust flag rather than the caller passing a pre-built params object, so this
 * helper stays generic over every trust-gated method's own params shape (`build/run`'s
 * `{ trust }`, `trace/eval`'s `{ trust }` — same field name, different sibling fields).
 */
export async function withTrustConfirmation<T>(
  reason: string,
  attempt: (trust: boolean) => Promise<T>,
): Promise<T> {
  try {
    return await attempt(false);
  } catch (error) {
    if (!isTrustRefusal(error)) {
      throw error;
    }
    const confirmed = await useTrustConfirmationStore.getState().request(reason);
    if (!confirmed) {
      throw error;
    }
    return attempt(true);
  }
}
