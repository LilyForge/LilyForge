// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, type ReactNode } from 'react';
import type { BridgeClient } from './client.js';
import { setCurrentBridgeClient } from './currentClient.js';
import { BridgeClientContext } from './BridgeContext.js';

export function BridgeClientProvider({
  client,
  children,
}: {
  client: BridgeClient | undefined;
  children: ReactNode;
}): React.JSX.Element {
  // Mirrors `client` into `currentClient.ts` for the one caller shape that has no hook context —
  // see that module's own doc for why this is not a second source of truth.
  useEffect(() => {
    setCurrentBridgeClient(client);
  }, [client]);
  return <BridgeClientContext.Provider value={client}>{children}</BridgeClientContext.Provider>;
}
