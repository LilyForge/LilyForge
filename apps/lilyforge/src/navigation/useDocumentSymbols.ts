// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The open document's outline, kept current as it is edited.
 *
 * # Why a hook rather than two copies
 *
 * The Structure panel and the breadcrumb bar both need exactly this, and both need it to follow the
 * *buffer* rather than the file on disk: an outline that only refreshes when a file is opened or
 * saved tells the user about a `\score` they deleted five minutes ago. Two components deriving that
 * separately would be two chances to get the debounce, the staleness key or the flat-response
 * fallback wrong.
 *
 * # Debounced, and keyed
 *
 * A document symbol request walks the file's whole CST, so it is not a per-keystroke operation; the
 * revision counter is bumped on a timer instead. And the answer is *derived against a key* rather
 * than cleared when the document changes — switching files must show the new file's outline or
 * nothing, never the previous file's for a frame.
 */

import { useEffect, useState } from 'react';
import type * as lsp from 'vscode-languageserver-protocol';

import { useLspClient } from '../editor/lsp/LspClientContext.js';
import { documentUri } from '../editor/sync/fileSync.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { log } from '../log.js';
import { useProjectStore } from '../stores/projectStore.js';

/** How long the buffer must be quiet before the outline is asked for again. Long enough that
 * ordinary typing produces no requests, short enough that pausing to look at the panel shows the
 * structure that is actually there. */
const REFRESH_DEBOUNCE_MS = 400;

/** One shared empty array, so "no outline" is a stable reference and does not re-render a tree on
 * every parent render. */
export const NO_SYMBOLS: readonly lsp.DocumentSymbol[] = [];

/** `lilyls` answers hierarchically; the flat `SymbolInformation[]` form is what an LSP client must
 * still accept from a server that chose it, and is not an outline. */
function asOutline(
  result: lsp.DocumentSymbol[] | lsp.SymbolInformation[] | null,
): readonly lsp.DocumentSymbol[] {
  const first = result?.[0];
  return first && 'range' in first ? (result as lsp.DocumentSymbol[]) : NO_SYMBOLS;
}

export function useDocumentSymbols(path: string | undefined): readonly lsp.DocumentSymbol[] {
  // Named `lspClient`, not `lsp`: `lsp` is this module's type namespace, and a value binding of
  // the same name in the same scope reads as a shadow even where TypeScript resolves it correctly.
  const lspClient = useLspClient();
  const root = useProjectStore((store) => store.project?.root);
  const model = useTabsStore((store) => (path ? store.documents[path]?.model : undefined));
  const [revision, setRevision] = useState(0);
  const [loaded, setLoaded] = useState<{ key: string; symbols: readonly lsp.DocumentSymbol[] } | null>(
    null,
  );

  useEffect(() => {
    if (!model) {
      return;
    }
    let timer: ReturnType<typeof setTimeout> | undefined;
    const subscription = model.onDidChangeContent(() => {
      clearTimeout(timer);
      timer = setTimeout(() => { setRevision((it) => it + 1); }, REFRESH_DEBOUNCE_MS);
    });
    return () => {
      clearTimeout(timer);
      subscription.dispose();
    };
  }, [model]);

  const key = `${path ?? ''}:${String(revision)}`;
  useEffect(() => {
    if (!lspClient || !root || !path) {
      return;
    }
    lspClient
      .documentSymbols({ textDocument: { uri: documentUri(root, path).toString() } })
      .then((result) => { setLoaded({ key, symbols: asOutline(result) }); })
      .catch((error: unknown) => {
        // A file `lilyls` has not opened, or one that did not parse at all, answers with nothing.
        // Both are ordinary states for a navigation surface, not failures to report.
        log.debug('navigation', 'no document symbols for this file', error);
        setLoaded({ key, symbols: NO_SYMBOLS });
      });
  }, [lspClient, root, path, key]);

  return loaded?.key === key ? loaded.symbols : NO_SYMBOLS;
}
