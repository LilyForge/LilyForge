// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The workspace search/replace panel: regex or literal
 * search across every file the open project's own index lists (`ls/workspace-search`), results
 * grouped by file in the virtualised `Tree` primitive (`searchResultsTree.ts`), and an optional
 * multi-file replace applied as one atomic `project/replace-in-files` call with a single visible
 * undo action (`project/undo-replace`) — never Monaco's own per-model undo, since a replaced file
 * need not be open as an editor tab at all.
 */

import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useLspClient } from '../editor/lsp/LspClientContext.js';
import { Button, Checkbox, Input, Tree } from '../design-system/primitives/index.js';
import { useSearchStore } from './searchStore.js';
import { buildResultsTree } from './searchResultsTree.js';
import { EmptyState } from '../design-system/composites/index.js';
import './SearchPanel.css';

export function SearchPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();

  const query = useSearchStore((store) => store.query);
  const setQuery = useSearchStore((store) => store.setQuery);
  const isRegex = useSearchStore((store) => store.isRegex);
  const setIsRegex = useSearchStore((store) => store.setIsRegex);
  const caseSensitive = useSearchStore((store) => store.caseSensitive);
  const setCaseSensitive = useSearchStore((store) => store.setCaseSensitive);
  const replacement = useSearchStore((store) => store.replacement);
  const setReplacement = useSearchStore((store) => store.setReplacement);

  const status = useSearchStore((store) => store.status);
  const matches = useSearchStore((store) => store.matches);
  const truncated = useSearchStore((store) => store.truncated);
  const searchError = useSearchStore((store) => store.searchError);
  const replaceStatus = useSearchStore((store) => store.replaceStatus);
  const filesChanged = useSearchStore((store) => store.filesChanged);
  const operationError = useSearchStore((store) => store.operationError);
  const undoStatus = useSearchStore((store) => store.undoStatus);

  const runSearch = useSearchStore((store) => store.runSearch);
  const applyReplace = useSearchStore((store) => store.applyReplace);
  const undo = useSearchStore((store) => store.undo);

  const handleSearch = (): void => {
    if (lsp) {
      void runSearch(lsp);
    }
  };
  const handleApply = (): void => {
    if (client) {
      void applyReplace(client);
    }
  };
  const handleUndo = (): void => {
    if (client) {
      void undo(client);
    }
  };

  return (
    <div className="lf-search">
      {/* Two borderless fields with their labels off screen, and the modifier toggles inline with
          the field they modify — rather than the four-row form this was, where "Search" appeared
          as a heading, again as a placeholder, and a third time on the button. The primary action
          is `primary` and the destructive-ish one is `ghost`: one obvious thing to press per row. */}
      <div className="lf-search__query">
        <Input
          variant="bare"
          icon="search"
          className="lf-search__field"
          label={t('search.query')}
          placeholder={t('search.queryPlaceholder')}
          value={query}
          onChange={setQuery}
        />
        <Checkbox isSelected={isRegex} onChange={setIsRegex} label={t('search.regex')} />
        <Checkbox
          isSelected={caseSensitive}
          onChange={setCaseSensitive}
          label={t('search.caseSensitive')}
        />
        <Button variant="primary" size="sm" onPress={handleSearch} isDisabled={!lsp || !query || replaceStatus === 'applying' || undoStatus === 'undoing'}>
          {t('search.search')}
        </Button>
      </div>

      <div className="lf-search__replace">
        <Input
          variant="bare"
          icon="pencil"
          className="lf-search__field"
          label={t('search.replacement')}
          placeholder={t('search.replacementPlaceholder')}
          value={replacement}
          onChange={setReplacement}
        />
        <Button
          variant="ghost"
          size="sm"
          onPress={handleApply}
          isDisabled={!client || matches.length === 0 || replaceStatus === 'applying' || undoStatus === 'undoing' || status === 'searching'}
        >
          {replaceStatus === 'applying' ? t('search.applying') : t('search.apply')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          onPress={handleUndo}
          isDisabled={!client || filesChanged.length === 0 || undoStatus === 'undoing' || replaceStatus === 'applying'}
        >
          {undoStatus === 'undoing' ? t('search.undoing') : t('search.undo')}
        </Button>
      </div>

      {operationError ? <p role="alert" className="lf-search__error">{operationError}</p> : null}
      {replaceStatus === 'applied' ? (
        <p className="lf-search__status">
          {t('search.applied', { count: filesChanged.length })}
        </p>
      ) : null}
      {undoStatus === 'undone' ? <p className="lf-search__status">{t('search.undone')}</p> : null}
      {searchError ? <p className="lf-search__error">{t('search.regexError', { error: searchError })}</p> : null}
      {truncated ? <p className="lf-search__truncated">{t('search.truncated')}</p> : null}

      {status === 'searching' ? (
        <p>{t('search.searching')}</p>
      ) : status === 'error' ? (
        <p>{t('search.error')}</p>
      ) : matches.length === 0 ? (
        <EmptyState icon="search" message={status === 'loaded' ? t('search.empty') : t('search.noQuery')} />
      ) : (
        <div className="lf-search__results">
          <Tree
            aria-label={t('search.resultsTitle')}
            items={buildResultsTree(matches)}
            selectionMode="none"
          />
        </div>
      )}
    </div>
  );
}
