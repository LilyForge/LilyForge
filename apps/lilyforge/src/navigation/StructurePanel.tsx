// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Structure panel: the open document's **outline**, and the project's **include tree**.
 *
 * # Why one panel with two tabs rather than two panels
 *
 * Both answer "what is in this project, and where", both are trees, and both are read while
 * looking at the same file — the outline says what is in it, the include tree says what it pulls
 * in and what pulls it in. Two dock panels would put them in different places in the workbench and
 * make the user choose which one to keep open. `Tabs` is the primitive this workbench already uses
 * for exactly this ("two views of the same subject in one region").
 *
 * # Where the data comes from
 *
 * The outline is `textDocument/documentSymbol`, answered by `lilyls::navigation::document_symbols`
 * — assignments, books, bookparts, scores, blocks and explicit contexts, nested as the CST nests
 * them. The include tree is `project/include-graph`, whose CLI equivalent is `lilyforge project
 * includes --tree`. Neither is computed here: this panel projects and navigates, per ADR-0004.
 */

import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { projectIncludeGraph } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { EmptyState } from '../design-system/composites/EmptyState.js';
import { Tabs, Tree } from '../design-system/primitives/index.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { log } from '../log.js';
import { useProjectStore } from '../stores/projectStore.js';
import { goToLocation } from './navigationStore.js';
import { buildIncludeTree, buildOutlineTree, parseStructureId } from './structureTrees.js';
import { useDocumentSymbols } from './useDocumentSymbols.js';
import './StructurePanel.css';

export function StructurePanel(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const root = useProjectStore((store) => store.project?.root);
  const activePath = useTabsStore(
    (store) => store.groups.find((group) => group.id === store.activeGroupId)?.activeTab ?? undefined,
  );
  const symbols = useDocumentSymbols(activePath);
  const [graph, setGraph] = useState<projectIncludeGraph.IncludeGraphDto | null>(null);

  const loadGraph = useCallback(() => {
    if (!client) {
      return;
    }
    client
      .request<{ entry?: string }, projectIncludeGraph.IncludeGraphDto>(
        'project/include-graph',
        {},
      )
      .then(setGraph)
      .catch((error: unknown) => {
        // "No project is open" and "this project has no entry point" both arrive here, and both
        // are ordinary states rather than failures — the empty state below says so.
        log.debug('navigation', 'no include graph is available', error);
        setGraph(null);
      });
  }, [client]);

  useEffect(() => {
    loadGraph();
  }, [loadGraph, root]);

  useEffect(() => {
    if (!client) {
      return;
    }
    return client.onEvent((event) => {
      // An `\include` added or a file created changes the graph, and a stale tree is worse than
      // no tree: it offers rows that navigate nowhere.
      if (event.topic === 'project/file-changed') {
        loadGraph();
      }
    });
  }, [client, loadGraph]);

  const outlineNodes = useMemo(() => buildOutlineTree(symbols), [symbols]);
  const includeNodes = useMemo(
    () => (graph ? [buildIncludeTree(graph.tree, t)] : []),
    [graph, t],
  );

  const navigate = useCallback(
    (id: string) => {
      const target = parseStructureId(id);
      if (!target || !root) {
        return;
      }
      const path = target.kind === 'file' ? absolute(root, target.path) : activePath;
      if (!path) {
        return;
      }
      void goToLocation({
        kind: 'file',
        path,
        position: { line: target.line, character: target.character },
        label: path,
      });
    },
    [root, activePath],
  );

  return (
    <div className="lf-structure">
      <Tabs
        aria-label={t('shell.structure.title')}
        items={[
          {
            id: 'outline',
            label: t('navigation.outline.title'),
            content:
              outlineNodes.length === 0 ? (
                <EmptyState
                  icon="list-tree"
                  message={t('navigation.outline.empty')}
                  hint={t('navigation.outline.emptyHint')}
                />
              ) : (
                <div className="lf-structure__tree">
                  <Tree
                    aria-label={t('navigation.outline.title')}
                    items={outlineNodes}
                    selectionMode="none"
                    onAction={(key) => { navigate(String(key)); }}
                  />
                </div>
              ),
          },
          {
            id: 'includes',
            label: t('navigation.include.title'),
            content:
              includeNodes.length === 0 ? (
                <EmptyState
                  icon="include"
                  message={t('navigation.include.empty')}
                  hint={t('navigation.include.emptyHint')}
                />
              ) : (
                <div className="lf-structure__tree">
                  <Tree
                    aria-label={t('navigation.include.title')}
                    items={includeNodes}
                    selectionMode="none"
                    onAction={(key) => { navigate(String(key)); }}
                  />
                  {graph && graph.cycles.length > 0 ? (
                    <p className="lf-structure__note" role="status">
                      {t('navigation.include.cycleCount', { count: graph.cycles.length })}
                    </p>
                  ) : null}
                </div>
              ),
          },
        ]}
      />
    </div>
  );
}

/** The include tree names files relative to the project root; every open helper takes absolute
 * paths. Mirrors `editor/sync/fileSync.ts`'s own private join, which is not exported. */
function absolute(root: string, relative: string): string {
  return relative.startsWith('/')
    ? relative
    : `${root.replace(/\/+$/, '')}/${relative.replace(/^\/+/, '')}`;
}
