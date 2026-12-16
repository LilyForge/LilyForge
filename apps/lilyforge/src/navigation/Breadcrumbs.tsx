// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The breadcrumb bar above the editor: **file and semantic containment**, as the design asks for.
 *
 * # What the two halves are
 *
 * The left half is the file's own path, one crumb per directory segment; the last crumb is the
 * file, and pressing it reveals it in the Project Explorer. The right half is the chain of outline
 * entries that contain the caret — `\book` › `\score` › `Staff "upper"` — from the same
 * `textDocument/documentSymbol` answer the Structure panel's outline uses, so the two can never
 * disagree about what contains what. Pressing one jumps to it.
 *
 * # "where the parser can establish it"
 *
 * The qualifier. A file whose parse recovered nothing yields no symbols, and the bar then
 * shows the path alone rather than a guess — a breadcrumb that names a containment the parser did
 * not find is worse than no breadcrumb, because it is read as fact.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';

import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useExplorerUiStore } from '../stores/explorerUiStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { goToLocation } from './navigationStore.js';
import { containingChain } from './structureTrees.js';
import { useDocumentSymbols } from './useDocumentSymbols.js';
import './Breadcrumbs.css';

/** One crumb: what it reads and, when it is a destination, where pressing it goes. */
interface Crumb {
  key: string;
  label: string;
  onPress?: () => void;
}

export function Breadcrumbs(): React.JSX.Element | null {
  const { t } = useTranslation();
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const path = useTabsStore(
    (store) => store.groups.find((group) => group.id === store.activeGroupId)?.activeTab ?? undefined,
  );
  const editor = useActiveEditorStore((store) => store.editors[activeGroupId]);

  const symbols = useDocumentSymbols(path);
  // The caret is *derived against a key* rather than cleared when the document changes: switching
  // files or splits must never show the previous file's chain for a frame, and an effect that
  // cleared it synchronously would be the cascading-render pattern React's own lint rule forbids.
  const [tracked, setTracked] = useState<{
    key: string;
    caret: { line: number; character: number } | null;
  } | null>(null);
  const documentKey = `${activeGroupId}:${path ?? ''}`;
  const trackedCaret = tracked?.key === documentKey ? tracked.caret : null;
  // Until the first cursor event arrives, the editor's own current position is the answer —
  // reading it is a plain getter with no side effect, and without it the bar would show only the
  // path until the user moved the caret. Kept as two numbers rather than the `Position` object the
  // getter returns, which is a fresh object every render and would defeat the memo below.
  const initialPosition = editor?.getPosition();
  const initialLine = initialPosition ? initialPosition.lineNumber - 1 : undefined;
  const initialCharacter = initialPosition ? initialPosition.column - 1 : undefined;
  const caret = useMemo(
    () =>
      trackedCaret ??
      (initialLine === undefined || initialCharacter === undefined
        ? null
        : { line: initialLine, character: initialCharacter }),
    [trackedCaret, initialLine, initialCharacter],
  );

  useEffect(() => {
    if (!editor) {
      return;
    }
    const subscription = editor.onDidChangeCursorPosition((event) => {
      setTracked({
        key: documentKey,
        caret: { line: event.position.lineNumber - 1, character: event.position.column - 1 },
      });
    });
    return () => { subscription.dispose(); };
  }, [editor, documentKey]);

  const crumbs = useMemo<Crumb[]>(() => {
    if (!path) {
      return [];
    }
    const relative = root && path.startsWith(`${root}/`) ? path.slice(root.length + 1) : path;
    const segments = relative.split('/').filter((segment) => segment !== '');
    const fileCrumbs: Crumb[] = segments.map((segment, index) => ({
      key: `path:${String(index)}`,
      label: segment,
      // Only the file itself is a destination: a directory crumb has nowhere to go that is not
      // already what the Project Explorer shows.
      onPress:
        index === segments.length - 1
          ? () => {
              useExplorerUiStore.getState().requestReveal(path);
              focusWorkbenchPanel('sidebar');
            }
          : undefined,
    }));

    const chain = caret ? containingChain(symbols, caret) : [];
    return [
      ...fileCrumbs,
      ...chain.map((symbol, index) => ({
        key: `symbol:${String(index)}:${symbol.name}`,
        label: symbol.detail ? `${symbol.name} (${symbol.detail})` : symbol.name,
        onPress: () => {
          void goToLocation({
            kind: 'file',
            path,
            position: {
              line: symbol.selectionRange.start.line,
              character: symbol.selectionRange.start.character,
            },
            label: symbol.name,
          });
        },
      })),
    ];
  }, [path, root, symbols, caret]);

  if (crumbs.length === 0) {
    return null;
  }

  return (
    <nav className="lf-breadcrumbs" aria-label={t('navigation.breadcrumbs.label')}>
      <ol className="lf-breadcrumbs__list">
        {crumbs.map((crumb) => (
          <li key={crumb.key} className="lf-breadcrumbs__item">
            {crumb.onPress ? (
              <button type="button" className="lf-breadcrumbs__button" onClick={crumb.onPress}>
                {crumb.label}
              </button>
            ) : (
              <span className="lf-breadcrumbs__text">{crumb.label}</span>
            )}
          </li>
        ))}
      </ol>
    </nav>
  );
}
