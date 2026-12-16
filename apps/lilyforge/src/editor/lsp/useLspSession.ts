// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Owns the `ls` session's lifecycle: one `LspClient` per open workspace,
 * created once `bridgeClient` and the restored
 * project's root are both known, `initialize`d against that root, and torn down if either
 * changes. Registers the Monaco providers and the diagnostics subscription exactly once per
 * session — never per mounted editor.
 */

import { useEffect, useState } from 'react';
import * as monaco from 'monaco-editor/editor/editor.api';
import type { BridgeClient } from '../../bridge/client.js';
import { LspClient } from './LspClient.js';
import { registerLilyPondProviders } from './providers.js';
import { applyPublishedDiagnostics, applyPublishedDiagnosticsToStore } from './diagnostics.js';
import { ensureLilyPondLanguageRegistered } from '../monaco/setup.js';
import { log } from '../../log.js';

const EMPTY_LEGEND = { tokenTypes: [], tokenModifiers: [] };

export function useLspSession(
  bridgeClient: BridgeClient | undefined,
  projectRoot: string | undefined,
): LspClient | undefined {
  const [session, setSession] = useState<LspClient | undefined>(undefined);

  useEffect(() => {
    if (!bridgeClient || !projectRoot) {
      return;
    }

    ensureLilyPondLanguageRegistered();
    const client = new LspClient(bridgeClient);
    let disposed = false;
    const disposables: monaco.IDisposable[] = [];

    // `resetWorkspace`, not `initialize`, unconditionally — including the first project of the
    // session: it is the one lifecycle path that stays correct whether this is the first project
    // opened or a switch away from a previous one (see `LspClient.resetWorkspace`'s own doc for
    // why a second `initialize` call cannot be reused for that).
    client
      .resetWorkspace(projectRoot)
      .then((result) => {
        if (disposed) {
          return;
        }
        client.initialized();
        const semanticTokens = result.capabilities.semanticTokensProvider;
        const legend = semanticTokens && 'legend' in semanticTokens ? semanticTokens.legend : EMPTY_LEGEND;
        disposables.push(registerLilyPondProviders(client, legend, bridgeClient, projectRoot));
        disposables.push(client.onPublishDiagnostics(applyPublishedDiagnostics));
        disposables.push(client.onPublishDiagnostics(applyPublishedDiagnosticsToStore));
        setSession(client);
      })
      .catch((error: unknown) => {
        log.error('ls-session', 'initialize failed; the editor will have no language features', error);
      });

    return () => {
      disposed = true;
      for (const disposable of disposables) {
        disposable.dispose();
      }
      client.dispose();
      setSession(undefined);
    };
  }, [bridgeClient, projectRoot]);

  return session;
}
