// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Grob Inspector: picks the most recent
 * instrumented build (the same "most recent history entry with a Manifest artifact" pattern
 * `PreviewPanel.tsx` already uses for "most recent with an SVG artifact"), offers a "rebuild with
 * inspection enabled" action when there is none yet (FR's own error-handling requirement — never
 * an empty panel presented as "no grobs found"), and otherwise hosts the filter bar, the query
 * results list, and a detail view per selected grob (the multi-select comparison).
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useBuildStore } from '../stores/buildStore.js';
import { Button, Checkbox, Input, Table, type TableRow } from '../design-system/primitives/index.js';
import { useGrobInspectorStore } from './grobInspectorStore.js';
import { grobIdKey, grobIdLabel } from '../grob/grobId.js';
import { mostRecentInstrumentedBuild } from '../grob/mostRecentInstrumentedBuild.js';
import { GrobDetailView } from './detail/GrobDetailView.js';
import { useRebuildWithInspection } from '../debugger/shared/useRebuildWithInspection.js';
import { InspectionActivity } from '../build/activity/BuildActivity.js';
import { EmptyState } from '../design-system/composites/index.js';
import './GrobInspectorPanel.css';

export function GrobInspectorPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const history = useBuildStore((store) => store.history);

  const buildId = useGrobInspectorStore((store) => store.buildId);
  const setBuildId = useGrobInspectorStore((store) => store.setBuildId);
  const filters = useGrobInspectorStore((store) => store.filters);
  const setFilters = useGrobInspectorStore((store) => store.setFilters);
  const status = useGrobInspectorStore((store) => store.status);
  const results = useGrobInspectorStore((store) => store.results);
  const selected = useGrobInspectorStore((store) => store.selected);
  const details = useGrobInspectorStore((store) => store.details);
  const runQuery = useGrobInspectorStore((store) => store.runQuery);
  const toggleSelection = useGrobInspectorStore((store) => store.toggleSelection);

  const buildError = useBuildStore((store) => store.error);

  const [kindFilter, setKindFilter] = useState('');
  const [interfaceFilter, setInterfaceFilter] = useState('');
  const { rebuilding, rebuild } = useRebuildWithInspection();

  const instrumented = useMemo(() => mostRecentInstrumentedBuild(history), [history]);

  useEffect(() => {
    setBuildId(instrumented?.id ?? null);
  }, [instrumented?.id, setBuildId]);

  useEffect(() => {
    if (buildId && client) {
      void runQuery(client);
    }
    // Re-query whenever the build or the committed filters change — not on every keystroke, which
    // is why `kindFilter`/`interfaceFilter` are local state until the "Query" button commits them.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [buildId, filters, client]);

  const handleApplyFilters = (): void => {
    setFilters({
      kind: kindFilter.trim() || undefined,
      interface: interfaceFilter.trim() || undefined,
    });
  };

  const rows: TableRow[] = results.map((grob) => {
    const key = grobIdKey(grob.id);
    const isSelected = selected.has(key);
    return {
      id: key,
      cells: {
        select: (
          <Checkbox
            isSelected={isSelected}
            aria-label={t('grobInspector.selectGrob', { label: grobIdLabel(grob.id) })}
            onChange={() => {
              if (client) {
                void toggleSelection(client, grob.id);
              }
            }}
          />
        ),
        kind: grob.kind,
        context: grob.id['context-path'].join('/') || t('grobInspector.unattached'),
        page: String(grob.page),
      },
    };
  });

  if (!buildId) {
    return (
      <div className="lf-grob-inspector lf-grob-inspector--empty">
        <InspectionActivity
          fallback={
            <EmptyState
              icon="search-code"
              message={t('grobInspector.noInstrumentedData')}
              action={
                <Button
                  onPress={rebuild}
                  isDisabled={rebuilding || !client}
                >
                  {rebuilding ? t('grobInspector.rebuilding') : t('grobInspector.rebuildWithInspection')}
                </Button>
              }
            />
          }
        />
        {buildError ? (
          <p className="lf-grob-inspector__error" role="alert">
            {t('build.manager.error', { message: buildError.message })}
          </p>
        ) : null}
      </div>
    );
  }

  return (
    <div className="lf-grob-inspector">
      <div className="lf-panel-toolbar lf-grob-inspector__filters">
        <Input
          variant="bare"
          icon="search"
          label={t('grobInspector.filterByKind')}
          placeholder={t('grobInspector.filterByKind')}
          value={kindFilter}
          onChange={setKindFilter}
        />
        <Input
          variant="bare"
          icon="search"
          label={t('grobInspector.filterByInterface')}
          placeholder={t('grobInspector.filterByInterface')}
          value={interfaceFilter}
          onChange={setInterfaceFilter}
        />
        <Button variant="ghost" size="sm" onPress={handleApplyFilters}>{t('grobInspector.applyFilters')}</Button>
        {/* Conformance fix: this was previously reachable only from the empty state before any
            instrumented build existed — once one did, there was no way to ask for a fresh one
            after editing the score, leaving this panel showing stale data indefinitely. */}
        <Button
          variant="ghost"
          size="sm"
          onPress={rebuild}
          isDisabled={rebuilding || !client}
        >
          {rebuilding ? t('grobInspector.rebuilding') : t('grobInspector.rebuildWithInspection')}
        </Button>
      </div>
      <div className="lf-grob-inspector__activity">
        <InspectionActivity />
      </div>
      {buildError ? (
        <p className="lf-grob-inspector__error" role="alert">
          {t('build.manager.error', { message: buildError.message })}
        </p>
      ) : null}

      <div className="lf-grob-inspector__body">
        <div className="lf-grob-inspector__results">
          {status === 'loading' ? (
            <p>{t('grobInspector.loading')}</p>
          ) : (
            <Table
              aria-label={t('grobInspector.resultsTable')}
              // Widths, not the `1fr`-each default: a 14px checkbox was being handed a quarter of
              // the table, and the context path — the column that actually distinguishes one grob
              // from another with the same type — was the one truncating.
              columns={[
                {
                  id: 'select',
                  label: t('grobInspector.columnSelect'),
                  isLabelHidden: true,
                  width: 40,
                  minWidth: 40,
                },
                { id: 'kind', label: t('grobInspector.columnKind'), width: 132, minWidth: 96 },
                { id: 'context', label: t('grobInspector.columnContext'), width: '1fr', minWidth: 160 },
                { id: 'page', label: t('grobInspector.columnPage'), width: 56, align: 'end' },
              ]}
              rows={rows}
            />
          )}
        </div>

        <div className="lf-grob-inspector__details">
          {selected.size === 0 ? (
            <EmptyState icon="search-code" message={t('grobInspector.noSelection')} />
          ) : (
            [...selected.entries()].map(([key, id]) => {
              const detail = details.get(key);
              return (
                <GrobDetailView
                  key={key}
                  buildId={buildId}
                  id={id}
                  detail={detail}
                  onFocusGrob={(target) => {
                    if (client) {
                      void toggleSelection(client, target);
                    }
                  }}
                />
              );
            })
          )}
        </div>
      </div>
    </div>
  );
}
