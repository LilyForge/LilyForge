// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The catalogue browser: grobs, interfaces, contexts and properties from
 * the **installed, version-matched** builtin database, searchable, with everything the database
 * actually records about each one.
 *
 * # Every answer states its version
 *
 * The header says which LilyPond release this describes, and says so *differently* when it is not
 * the release that was asked for. The last bullet — "clear unsupported/unknown states when the
 * active build and source version differ" — is not an error path here: an approximate answer is
 * useful and is the ordinary case for a project pinned to a release with no embedded database, so
 * it is shown and labelled rather than withheld.
 *
 * # Nothing on this screen is hard-coded
 *
 * No list of grob names, no property table, no type predicates. Everything comes from
 * `catalog/search`/`catalog/entry`, which is the finding: a frontend list would be a second
 * vocabulary, frozen at whatever release the developer had installed.
 */

import { useCallback, useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button, Input, Select, Table, type TableRow } from '../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../design-system/composites/index.js';
import { useCatalogStore, type CatalogKind } from '../stores/catalogStore.js';
import { CatalogDetail } from './CatalogDetail.js';
import './CatalogPanel.css';

/** How long the query field must be quiet before searching. The database is embedded and the
 * search is in-process, so this is small — it exists to stop a request per keystroke, not to hide
 * latency the user would otherwise feel. */
const DEBOUNCE_MS = 150;

const KINDS: readonly (CatalogKind | '')[] = ['', 'grob', 'property', 'interface', 'context'];

export function CatalogPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const text = useCatalogStore((store) => store.text);
  const kind = useCatalogStore((store) => store.kind);
  const grob = useCatalogStore((store) => store.grob);
  const entries = useCatalogStore((store) => store.entries);
  const total = useCatalogStore((store) => store.total);
  const version = useCatalogStore((store) => store.version);
  const exactVersion = useCatalogStore((store) => store.exactVersion);
  const status = useCatalogStore((store) => store.status);
  const selection = useCatalogStore((store) => store.selection);
  const setQuery = useCatalogStore((store) => store.setQuery);
  const search = useCatalogStore((store) => store.search);
  const select = useCatalogStore((store) => store.select);

  useEffect(() => {
    if (!client) {
      return;
    }
    const timer = setTimeout(() => { void search(client); }, DEBOUNCE_MS);
    return () => { clearTimeout(timer); };
  }, [client, search, text, kind, grob]);

  const rows = useMemo<TableRow[]>(
    () =>
      entries.map((entry) => ({
        id: `${entry.kind}:${entry.name}`,
        cells: {
          name: <span className="lf-catalog__name">{entry.name}</span>,
          kind: t(KIND_LABEL[entry.kind]),
          // Empty when the installation carries none — never invented, so an empty cell here is a
          // fact about the database rather than a rendering gap.
          summary: <span title={entry.summary}>{entry.summary}</span>,
        },
      })),
    [entries, t],
  );

  const openEntry = useCallback(
    (id: string) => {
      const [entryKind, ...rest] = id.split(':');
      if (!client || !entryKind) {
        return;
      }
      void select(client, { kind: entryKind as CatalogKind, name: rest.join(':') });
    },
    [client, select],
  );

  const kindOptions = useMemo(
    () => KINDS.map((value) => ({ id: value, label: t(value === '' ? 'catalog.allKinds' : KIND_LABEL[value]) })),
    [t],
  );

  return (
    <div className="lf-catalog">
      <div className="lf-panel-toolbar lf-catalog__toolbar">
        <Input
          variant="bare"
          icon="search"
          className="lf-catalog__search"
          label={t('catalog.search')}
          placeholder={t('catalog.searchPlaceholder')}
          value={text}
          onChange={(value) => { setQuery({ text: value }); }}
        />
        <Select
          label={t('catalog.kind')}
          items={kindOptions}
          value={kind ?? ''}
          onChange={(key) => { setQuery({ kind: String(key) === '' ? null : (String(key) as CatalogKind) }); }}
        />
        {grob ? (
          <span className="lf-catalog__scope" role="status">
            {t('catalog.scopedToGrob', { grob })}
            <Button variant="ghost" size="sm" onPress={() => { setQuery({ grob: null }); }}>
              {t('catalog.clearScope')}
            </Button>
          </span>
        ) : null}
        {version ? (
          <StatusChip
            tone={exactVersion ? 'info' : 'warning'}
            label={
              exactVersion
                ? t('catalog.version', { version })
                : t('catalog.versionApproximate', { version })
            }
            detail={exactVersion ? undefined : t('catalog.versionApproximateDetail')}
          />
        ) : null}
      </div>

      <div className="lf-catalog__body">
        {entries.length === 0 ? (
          <EmptyState
            icon="search-code"
            message={t(status === 'loading' ? 'catalog.loading' : 'catalog.empty')}
            hint={t('catalog.emptyHint')}
          />
        ) : (
          <div className="lf-catalog__list">
            <Table
              aria-label={t('shell.catalog.title')}
              columns={[
                { id: 'name', label: t('catalog.columnName'), width: '1fr', minWidth: 160 },
                { id: 'kind', label: t('catalog.columnKind'), width: 110 },
                { id: 'summary', label: t('catalog.columnSummary'), width: '2fr', minWidth: 180 },
              ]}
              rows={rows}
              selectionMode="single"
              selectedKeys={selection ? [`${selection.kind}:${selection.name}`] : []}
              onSelectionChange={(keys) => {
                const [first] = [...(keys as Set<React.Key>)];
                if (first !== undefined) {
                  openEntry(String(first));
                }
              }}
            />
            {total > entries.length ? (
              <p className="lf-catalog__note" role="status">
                {t('catalog.truncated', { shown: entries.length, total })}
              </p>
            ) : null}
          </div>
        )}
        <CatalogDetail />
      </div>
    </div>
  );
}

/** The i18n key per kind. A `Record`, not a `t(\`catalog.kind.${kind}\`)` template, because
 * `i18next-cli`'s static extractor cannot see a key built from a variable and would prune all four
 * as unused — `shell/workbench/registry.ts::workbenchPanelTitle` records the same constraint. */
const KIND_LABEL: Record<CatalogKind, string> = {
  grob: 'catalog.kindGrob',
  property: 'catalog.kindProperty',
  interface: 'catalog.kindInterface',
  context: 'catalog.kindContext',
};
