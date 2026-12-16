// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, type ReactNode } from 'react';
import type { LspClient } from './LspClient.js';
import { setCurrentLspClient } from './currentLspClient.js';
import { LspClientContext } from './LspClientContext.js';

export function LspClientProvider({
  client,
  children,
}: {
  client: LspClient | undefined;
  children: ReactNode;
}): React.JSX.Element {
  // Mirrors `client` into `currentLspClient.ts`, for the one caller shape with no hook context —
  // see that module's own doc.
  useEffect(() => {
    setCurrentLspClient(client);
  }, [client]);
  return <LspClientContext.Provider value={client}>{children}</LspClientContext.Provider>;
}
