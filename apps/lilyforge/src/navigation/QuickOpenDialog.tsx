// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Quick Open, Go to Symbol in Workspace and Recent Locations, as one keyboard-driven dialog.
 *
 * # One dialog
 *
 * The three lists differ only in where their candidates come from and what a row reads like. A `@`
 * at the front of the query switches to symbols and a `~` to recent locations — the prefix
 * convention every editor's Quick Open has settled on — which is only possible because there is
 * one query field. The palette's own shortcut (Ctrl/Cmd+Shift+P) is deliberately not one of these:
 * commands are not places.
 *
 * # Where the candidates come from
 *
 * Files: `project/list-files`, the same method the Project Explorer reads. Symbols:
 * `workspace/symbol`, answered by `lilyls::navigation::workspace_symbols`. Recent locations: this
 * session's own navigation history. The scoping note is respected exactly — `quickOpen.ts`
 * *orders* what those return and discovers nothing.
 *
 * # Why the LSP client comes from `currentLspClient`
 *
 * This dialog is mounted in `Shell.tsx`, above `PanelHost`'s `LspClientProvider`, because it must
 * be reachable whether or not any panel is showing. That is the caller shape
 * `editor/lsp/currentLspClient.ts` exists for.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import fuzzysort from 'fuzzysort';
import {
  ModalOverlay,
  Modal,
  Dialog as AriaDialog,
  ListBox,
  ListBoxItem,
} from 'react-aria-components';
import type * as lsp from 'vscode-languageserver-protocol';
import type { projectFileTree } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { log } from '../log.js';
import { useProjectStore } from '../stores/projectStore.js';
import { goToLocation, useNavigationStore, type NavigationLocation } from './navigationStore.js';
import { quickOpenItem, rankQuickOpen, type QuickOpenItem } from './quickOpen.js';
import { useQuickOpenStore, type QuickOpenMode } from './quickOpenStore.js';
import './QuickOpenDialog.css';

/** How long to wait after a keystroke before asking `lilyls` again. Symbol search walks every
 * entry point's index, so a request per keystroke on a large project is real work thrown away. */
const SYMBOL_DEBOUNCE_MS = 120;

/** The prefix that switches the query into each mode, and the mode each one selects. */
const MODE_PREFIX: Readonly<Record<string, QuickOpenMode>> = { '@': 'symbol', '~': 'recent' };

/** One row of whichever list is showing. `secondary` is the dimmer trailing text: a file's
 * directory, a symbol's file, a location's position. */
interface Row {
  id: string;
  primary: string;
  secondary: string;
  location: NavigationLocation;
}

export function QuickOpenDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useQuickOpenStore((store) => store.isOpen);
  const mode = useQuickOpenStore((store) => store.mode);
  const setMode = useQuickOpenStore((store) => store.setMode);
  const close = useQuickOpenStore((store) => store.close);
  const root = useProjectStore((store) => store.project?.root);
  const history = useNavigationStore((store) => store.history);

  const [query, setQuery] = useState('');
  const [files, setFiles] = useState<readonly QuickOpenItem[]>([]);
  const [symbols, setSymbols] = useState<readonly lsp.SymbolInformation[]>([]);

  // Reset the query when the dialog closes, adjusted during render rather than in an effect —
  // `CommandPalette.tsx`'s own pattern, and for its reason: the reset has to be visible before the
  // closed dialog's DOM is ever shown again, not one render later.
  const [wasOpen, setWasOpen] = useState(isOpen);
  if (isOpen !== wasOpen) {
    setWasOpen(isOpen);
    if (!isOpen) {
      setQuery('');
    }
  }

  // A typed prefix is a mode switch, so `@melody` searches symbols even when the dialog was opened
  // as a file picker.
  const prefixed = MODE_PREFIX[query.slice(0, 1)];
  const effectiveMode = prefixed ?? mode;
  const term = prefixed ? query.slice(1) : query;

  useEffect(() => {
    if (!isOpen || !client) {
      return;
    }
    client
      .request<undefined, projectFileTree.FileTreeDto>('project/list-files', undefined)
      .then((tree) => {
        setFiles(tree.files.map((file) => quickOpenItem(file.path, tree.root || root)));
      })
      .catch((error: unknown) => {
        log.error('navigation', 'could not list project files for Quick Open', error);
      });
  }, [isOpen, client, root]);

  useEffect(() => {
    if (!isOpen || effectiveMode !== 'symbol') {
      return;
    }
    const lspClient = getCurrentLspClient();
    if (!lspClient) {
      return;
    }
    const timer = setTimeout(() => {
      lspClient
        .workspaceSymbols({ query: term })
        .then((result) => { setSymbols(result ?? []); })
        .catch((error: unknown) => {
          log.error('navigation', 'workspace symbol search failed', error);
        });
    }, SYMBOL_DEBOUNCE_MS);
    return () => { clearTimeout(timer); };
  }, [isOpen, effectiveMode, term]);

  const rows = useMemo<Row[]>(() => {
    switch (effectiveMode) {
      case 'file':
        return rankQuickOpen(term, files, recentFilePaths(history)).map((item) => ({
          id: item.path,
          primary: item.name,
          secondary: directoryOf(item.relativePath),
          location: { kind: 'file', path: item.path, label: item.relativePath },
        }));
      case 'symbol':
        // `lilyls` already filtered by substring; this only *orders*, per the scoping note.
        return (term.trim() === ''
          ? [...symbols]
          : fuzzysort.go(term, symbols, { key: 'name', limit: 50 }).map((hit) => hit.obj)
        ).map((symbol, index) => ({
          id: `${symbol.name}:${symbol.location.uri}:${String(symbol.location.range.start.line)}:${String(index)}`,
          primary: symbol.name,
          secondary: symbol.containerName ?? fileNameOf(symbol.location.uri),
          location: {
            kind: 'file',
            path: pathOfUri(symbol.location.uri),
            position: {
              line: symbol.location.range.start.line,
              character: symbol.location.range.start.character,
            },
            label: symbol.name,
          },
        }));
      case 'recent':
        return useNavigationStore
          .getState()
          .recent()
          .map((location, index) => ({
            id: `${String(index)}:${location.label}`,
            primary: location.label,
            secondary: recentDetail(location, t),
            location,
          }));
    }
  }, [effectiveMode, term, files, symbols, history, t]);

  function activate(row: Row | undefined): void {
    if (!row) {
      return;
    }
    close();
    void goToLocation(row.location);
  }

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(open) => { if (!open) { close(); } }}
      isDismissable
      className="lf-quick-open__overlay"
    >
      <Modal className="lf-quick-open__modal">
        <AriaDialog aria-label={t('navigation.quickOpen.title')} className="lf-quick-open">
          <input
            autoFocus
            type="text"
            className="lf-quick-open__input"
            placeholder={placeholderFor(effectiveMode, t)}
            value={query}
            onChange={(event) => { setQuery(event.target.value); }}
            onKeyDown={(event) => {
              if (event.key === 'Enter') {
                activate(rows[0]);
              }
              // Tab cycles the three modes, so the prefixes are a shortcut rather than the only
              // way to reach a list — a user who does not know them is not stuck in one.
              if (event.key === 'Tab') {
                event.preventDefault();
                const order: QuickOpenMode[] = ['file', 'symbol', 'recent'];
                const next = order[(order.indexOf(effectiveMode) + 1) % order.length];
                if (next) {
                  setMode(next);
                  setQuery(term);
                }
              }
            }}
            aria-label={t('navigation.quickOpen.title')}
          />
          <ListBox
            aria-label={t('navigation.quickOpen.results')}
            items={rows}
            selectionMode="none"
            className="lf-quick-open__list"
            renderEmptyState={() => (
              <div className="lf-quick-open__empty">{t('navigation.quickOpen.empty')}</div>
            )}
            onAction={(key) => { activate(rows.find((row) => row.id === key)); }}
          >
            {(row) => (
              <ListBoxItem id={row.id} textValue={row.primary} className="lf-quick-open__item">
                <span className="lf-quick-open__primary">{row.primary}</span>
                <span className="lf-quick-open__secondary">{row.secondary}</span>
              </ListBoxItem>
            )}
          </ListBox>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

function placeholderFor(mode: QuickOpenMode, t: (key: string) => string): string {
  switch (mode) {
    case 'file':
      return t('navigation.quickOpen.filePlaceholder');
    case 'symbol':
      return t('navigation.quickOpen.symbolPlaceholder');
    case 'recent':
      return t('navigation.quickOpen.recentPlaceholder');
  }
}

/** The absolute paths of every file location in the history, most recent first and without
 * repeats — what `rankQuickOpen`'s recency bonus reads. */
function recentFilePaths(history: readonly NavigationLocation[]): string[] {
  const out: string[] = [];
  for (let i = history.length - 1; i >= 0; i -= 1) {
    const location = history[i];
    if (location?.kind === 'file' && !out.includes(location.path)) {
      out.push(location.path);
    }
  }
  return out;
}

function directoryOf(relativePath: string): string {
  const cut = relativePath.lastIndexOf('/');
  return cut < 0 ? '' : relativePath.slice(0, cut);
}

function fileNameOf(uri: string): string {
  return uri.split('/').pop() ?? uri;
}

/** A `file://` URI's own filesystem path. `lilyls` answers with URIs; every open helper in this
 * application takes paths. */
function pathOfUri(uri: string): string {
  try {
    return decodeURIComponent(new URL(uri).pathname);
  } catch {
    return uri;
  }
}

function recentDetail(location: NavigationLocation, t: (key: string) => string): string {
  switch (location.kind) {
    case 'file':
      return location.position ? `${t('navigation.line')} ${String(location.position.line + 1)}` : '';
    case 'preview':
      return t('navigation.kind.preview');
    case 'grob':
      return t('navigation.kind.grob');
  }
}
