// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A plain (non-hook) mirror of the current {@link LspClient}, for the one kind of caller that
 * genuinely cannot use {@link useLspClient}: a command registered in `commands/registry` — the
 * same reason `bridge/currentClient.ts` mirrors {@link BridgeClient} for that caller shape. Kept
 * to this one purpose: every component-tree consumer still reads the client through
 * `LspClientContext`/`useLspClient`, never this module.
 */

import type { LspClient } from './LspClient.js';

let current: LspClient | undefined;

export function getCurrentLspClient(): LspClient | undefined {
  return current;
}

export function setCurrentLspClient(client: LspClient | undefined): void {
  current = client;
}
