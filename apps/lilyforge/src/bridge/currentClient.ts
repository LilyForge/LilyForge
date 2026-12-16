// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A plain (non-hook) mirror of the current {@link BridgeClient}, for the one kind of caller that
 * genuinely cannot use {@link useBridgeClient}: a command registered in `commands/registry`.
 * A `Command.run()` is a plain function, not a
 * component — it has no hook context — but it still needs "whichever client is live right now",
 * exactly what every component already gets from `BridgeContext`. Kept to this one purpose: every
 * component-tree consumer still reads the client through `BridgeContext`/`useBridgeClient`, never
 * this module.
 */

import type { BridgeClient } from './client.js';

let current: BridgeClient | undefined;

export function getCurrentBridgeClient(): BridgeClient | undefined {
  return current;
}

export function setCurrentBridgeClient(client: BridgeClient | undefined): void {
  current = client;
}
