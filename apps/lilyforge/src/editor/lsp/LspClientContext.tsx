// SPDX-License-Identifier: GPL-3.0-or-later

/** Makes the one {@link LspClient} `useLspSession` owns reachable from both `EditorAreaPanel`
 * (opens tabs, sends `didChange`) and `SidebarPanel`'s Project Explorer (opens tabs too, from a
 * file double-click) — the same cross-panel reachability problem `BridgeContext.tsx` solves for
 * `BridgeClient`, for the same reason. */

import { createContext, useContext } from 'react';
import type { LspClient } from './LspClient.js';

export const LspClientContext = createContext<LspClient | undefined>(undefined);

/** The current session's {@link LspClient}, or `undefined` before `ls/initialize` has resolved
 * (or before a project is even open) — every caller already has to handle "no session yet". */
export function useLspClient(): LspClient | undefined {
  return useContext(LspClientContext);
}
