// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Spacing/Break panel: horizontal spacing, line
 * breaks and page breaks, one panel with a mode toggle mirroring `lilyforge grob spacing`'s own
 * single command plus `--breaks`/`--pages` flags — never three separate panels for what the CLI
 * itself treats as one command's modes. Also hosts the before/after comparison mode
 * (`trace/diff`), rendered to the exact limit of what `grobtrace::diff` collected: constraints and
 * counts, never a claim about *why* one global solution beat another.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import type { traceDiffResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { Button, Input, Select, Table, type TableRow } from '../../design-system/primitives/index.js';
import {
  EmptyState,
  StatusChip,
  analysisCompletenessToEvidence,
  completenessLabel,
  completenessDetail,
} from '../../design-system/composites/index.js';
import { useSpacingStore, type SpacingMode } from './spacingStore.js';
import type { traceSpacingResult } from '@lilyforge/lilybridge-client';
import { mostRecentInstrumentedBuild } from '../../grob/mostRecentInstrumentedBuild.js';
import { grobIdLabel } from '../../grob/grobId.js';
import { queryDiff } from '../../trace/debuggerActions.js';
import { RebuildWithInspectionAction } from '../shared/RebuildWithInspectionAction.js';
import { InspectionActivity } from '../../build/activity/BuildActivity.js';
import './SpacingPanel.css';

const MODE_LABEL_KEYS: Record<SpacingMode, string> = {
  horizontal: 'debugger.spacing.modes.horizontal',
  'line-breaks': 'debugger.spacing.modes.lineBreaks',
  'page-breaks': 'debugger.spacing.modes.pageBreaks',
};

const COLUMN_KIND_LABEL_KEYS: Record<traceSpacingResult.ColumnKindDto, string> = {
  musical: 'debugger.spacing.columnKinds.musical',
  'non-musical': 'debugger.spacing.columnKinds.nonMusical',
};

const CLASSIFICATION_LABEL_KEYS: Record<traceSpacingResult.SpacingClassificationDto, string> = {
  compressed: 'debugger.spacing.classes.compressed',
  balanced: 'debugger.spacing.classes.balanced',
  loose: 'debugger.spacing.classes.loose',
  unknown: 'debugger.spacing.classes.unknown',
};

export function SpacingPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const history = useBuildStore((store) => store.history);
  const buildError = useBuildStore((store) => store.error);

  const buildId = useSpacingStore((store) => store.buildId);
  const setBuildId = useSpacingStore((store) => store.setBuildId);
  const mode = useSpacingStore((store) => store.mode);
  const setMode = useSpacingStore((store) => store.setMode);
  const system = useSpacingStore((store) => store.system);
  const setSystem = useSpacingStore((store) => store.setSystem);
  const status = useSpacingStore((store) => store.status);
  const spacing = useSpacingStore((store) => store.spacing);
  const breaks = useSpacingStore((store) => store.breaks);
  const runQuery = useSpacingStore((store) => store.runQuery);

  const [systemInput, setSystemInput] = useState('');
  // In the store so the Artifact Manager can route two artifacts into this
  // comparison rather than grow a second diff surface (`spacingStore.ts`'s own note).
  const compareWith = useSpacingStore((store) => store.compareWith);
  const setCompareWith = useSpacingStore((store) => store.setCompareWith);
  const [diff, setDiff] = useState<traceDiffResult.GeometryDiffDto | null>(null);
  const [diffError, setDiffError] = useState<string | null>(null);

  const instrumented = useMemo(() => mostRecentInstrumentedBuild(history), [history]);

  useEffect(() => {
    setBuildId(instrumented?.id ?? null);
  }, [instrumented?.id, setBuildId]);

  useEffect(() => {
    if (buildId && client) {
      void runQuery(client);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [buildId, mode, system, client]);

  const handleCompare = async (): Promise<void> => {
    if (!client || !buildId || !compareWith.trim()) {
      return;
    }
    setDiffError(null);
    try {
      const result = await queryDiff(client, buildId, compareWith.trim());
      setDiff(result);
    } catch (error) {
      setDiff(null);
      setDiffError(error instanceof Error ? error.message : String(error));
    }
  };

  if (!buildId) {
    return (
      <div className="lf-spacing lf-spacing--empty">
        <InspectionActivity
          fallback={
            <EmptyState
              icon="move-horizontal"
              message={t('debugger.spacing.noInstrumentedData')}
              action={<RebuildWithInspectionAction />}
            />
          }
        />
        {buildError ? (
          <p className="lf-spacing__error" role="alert">
            {t('build.manager.error', { message: buildError.message })}
          </p>
        ) : null}
      </div>
    );
  }

  /**
   * One measurement cell. Three things it settles, all of which this table previously got wrong in
   * three different ways at once: a measured distance is right-aligned and set in tabular figures
   * (a column of numbers is read by comparing digit positions, and proportional figures make the
   * decimal points wander); an absent measurement says the same thing in every column (`Actual`
   * rendered an em dash while `Ideal` and `Minimum` rendered "not observed", for the identical
   * `null`); and the absence is styled as absence rather than as a value.
   */
  const distance = (value: number | null | undefined): React.ReactNode =>
    value === null || value === undefined ? (
      <span className="lf-spacing__unobserved">{t('debugger.spacing.notObserved')}</span>
    ) : (
      <span className="lf-numeric">{value.toFixed(3)}</span>
    );

  const horizontalRows: TableRow[] = (spacing?.columns ?? []).map((column, index) => ({
    id: String(index),
    cells: {
      kind: t(COLUMN_KIND_LABEL_KEYS[column.kind]),
      grob: grobIdLabel(column.column),
      actual: distance(column['actual-distance']),
      ideal: distance(column['ideal-distance']),
      minimum: distance(column['minimum-distance']),
      attached: <span className="lf-numeric">{column.attached.length}</span>,
    },
  }));

  const breakRows: TableRow[] = (breaks?.candidates ?? []).map((candidate, index) => ({
    id: String(index),
    cells: {
      grob: grobIdLabel(candidate.column),
      permission: candidate.permission ?? '—',
      penalty: candidate.penalty === null || candidate.penalty === undefined ? '—' : candidate.penalty.toFixed(2),
      selected:
        candidate.selected === null || candidate.selected === undefined
          ? t('debugger.spacing.notObserved')
          : candidate.selected
            ? t('debugger.spacing.selected')
            : t('debugger.spacing.notSelected'),
    },
  }));

  return (
    <div className="lf-spacing">
      <div className="lf-panel-toolbar lf-spacing__filters">
        <Select
          variant="bare"
          label={t('debugger.spacing.mode')}
          items={(['horizontal', 'line-breaks', 'page-breaks'] as const).map((id) => ({
            id,
            label: t(MODE_LABEL_KEYS[id]),
          }))}
          value={mode}
          onChange={(key) => { setMode(key as SpacingMode); }}
        />
        <Input
          variant="bare"
          label={t('debugger.spacing.filterSystem')}
          placeholder={t('debugger.spacing.filterSystem')}
          value={systemInput}
          onChange={setSystemInput}
        />
        <Button
          variant="ghost"
          size="sm"
          onPress={() => { setSystem(systemInput.trim() ? Number(systemInput) : undefined); }}
        >
          {t('debugger.spacing.applyFilters')}
        </Button>
        {/* Conformance fix: previously reachable only from the empty state before any
            instrumented build existed — once one did, there was no way to ask for a fresh one
            after editing the score. */}
        <RebuildWithInspectionAction variant="ghost" size="sm" />
      </div>
      <div className="lf-spacing__activity">
        <InspectionActivity />
      </div>
      {buildError ? (
        <p className="lf-spacing__error" role="alert">
          {t('build.manager.error', { message: buildError.message })}
        </p>
      ) : null}

      {status === 'loading' ? (
        <p>{t('debugger.spacing.loading')}</p>
      ) : mode === 'horizontal' ? (
        spacing ? (
          <>
            <p className="lf-spacing__summary">
              {t('debugger.spacing.classification', {
                value: t(CLASSIFICATION_LABEL_KEYS[spacing.classification]),
              })}
              {spacing.completeness.kind !== 'complete' ? (
                <StatusChip
                  tone={analysisCompletenessToEvidence(spacing.completeness)}
                  label={completenessLabel(t, spacing.completeness)}
                  detail={completenessDetail(spacing.completeness)}
                />
              ) : null}
            </p>
            <Table
              aria-label={t('debugger.spacing.horizontalTable')}
              // The three distances are measurements and are right-aligned; the column label they
              // describe takes whatever width is left, because a grob id is the one value here
              // with no bounded length.
              columns={[
                { id: 'kind', label: t('debugger.spacing.columnKind'), width: 108 },
                { id: 'grob', label: t('debugger.spacing.columnColumn'), width: '1fr', minWidth: 160 },
                { id: 'actual', label: t('debugger.spacing.columnActual'), width: 128, align: 'end' },
                { id: 'ideal', label: t('debugger.spacing.columnIdeal'), width: 128, align: 'end' },
                { id: 'minimum', label: t('debugger.spacing.columnMinimum'), width: 140, align: 'end' },
                { id: 'attached', label: t('debugger.spacing.columnAttached'), width: 88, align: 'end' },
              ]}
              rows={horizontalRows}
            />
          </>
        ) : (
          <EmptyState icon="move-horizontal" message={t('debugger.spacing.empty')} />
        )
      ) : breaks ? (
        <>
          {breaks.completeness.kind !== 'complete' ? (
            <p className="lf-spacing__summary">
              <StatusChip
                tone={analysisCompletenessToEvidence(breaks.completeness)}
                label={completenessLabel(t, breaks.completeness)}
                detail={completenessDetail(breaks.completeness)}
              />
            </p>
          ) : null}
          <Table
            aria-label={t('debugger.spacing.breakTable')}
            columns={[
              { id: 'grob', label: t('debugger.spacing.columnColumn') },
              { id: 'permission', label: t('debugger.spacing.columnPermission') },
              { id: 'penalty', label: t('debugger.spacing.columnPenalty') },
              { id: 'selected', label: t('debugger.spacing.columnSelected') },
            ]}
            rows={breakRows}
          />
        </>
      ) : (
        <EmptyState icon="move-horizontal" message={t('debugger.spacing.empty')} />
      )}

      <div className="lf-spacing__compare">
        <h3 className="lf-label-micro">{t('debugger.spacing.compareTitle')}</h3>
        <div className="lf-spacing__compare-controls">
          <Input
            variant="bare"
            label={t('debugger.spacing.compareBuildId')}
            placeholder={t('debugger.spacing.compareBuildId')}
            value={compareWith}
            onChange={setCompareWith}
          />
          <Button variant="ghost" size="sm" onPress={() => { void handleCompare(); }}>
            {t('debugger.spacing.compareRun')}
          </Button>
        </div>
        {diffError ? <p className="lf-spacing__compare-error">{diffError}</p> : null}
        {diff ? (
          <p>
            {t('debugger.spacing.compareSummary', {
              added: diff.changes.filter((change) => change.kind.kind === 'added').length,
              removed: diff.changes.filter((change) => change.kind.kind === 'removed').length,
              moved: diff.changes.filter((change) => change.kind.kind === 'moved').length,
              passed: diff['policy-result'].passed
                ? t('debugger.spacing.policyPassed')
                : t('debugger.spacing.policyFailed'),
            })}
          </p>
        ) : null}
      </div>
    </div>
  );
}
