// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Collisions panel: picks the most recent
 * instrumented build (`GrobInspectorPanel.tsx`'s own established pattern, via
 * `mostRecentInstrumentedBuild`), offers filters mirroring `lilyforge grob collisions`'s own flags
 * (page, proximity threshold, axis) plus a client-side severity refinement, and lists every
 * finding grouped by severity with jump-to-grob and jump-to-source actions.
 *
 * A finding's `responsible` field is rendered honestly when absent (the rule: "a
 * `Collision` with no responsible-property evidence shows both participants without an invented
 * cause") — this panel never fills that gap with a guess.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import type { traceCollisionsResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { useBuildStore } from '../../stores/buildStore.js';
import {
  Button,
  Input,
  Menu,
  Select,
  Table,
  type TableColumn,
  type TableRow,
} from '../../design-system/primitives/index.js';
import {
  EmptyState,
  StatusChip,
  type StatusChipTone,
  analysisCompletenessToEvidence,
  completenessLabel,
  completenessDetail,
} from '../../design-system/composites/index.js';
import { useCollisionsStore, type CollisionsFilters } from './collisionsStore.js';
import { mostRecentInstrumentedBuild } from '../../grob/mostRecentInstrumentedBuild.js';
import { grobIdLabel } from '../../grob/grobId.js';
import { openGrobAtSource } from '../../grob/grobActions.js';
import { revealGrobInInspector } from '../../grob-inspector/revealGrobInInspector.js';
import { RebuildWithInspectionAction } from '../shared/RebuildWithInspectionAction.js';
import { InspectionActivity } from '../../build/activity/BuildActivity.js';
import './CollisionsPanel.css';

const SEVERITY_LABEL_KEYS: Record<traceCollisionsResult.CollisionSeverityDto, string> = {
  high: 'debugger.collisions.severity.high',
  medium: 'debugger.collisions.severity.medium',
  low: 'debugger.collisions.severity.low',
  info: 'debugger.collisions.severity.info',
};

const CONTACT_LABEL_KEYS: Record<traceCollisionsResult.ContactKindDto, string> = {
  collision: 'debugger.collisions.contact.collision',
  contact: 'debugger.collisions.contact.contact',
  proximity: 'debugger.collisions.contact.proximity',
};

const KIND_LABEL_KEYS: Record<Exclude<traceCollisionsResult.CollisionKindDto['kind'], 'other'>, string> = {
  'note-stem': 'debugger.collisions.kind.noteStem',
  'note-accidental': 'debugger.collisions.kind.noteAccidental',
  'articulation-curve': 'debugger.collisions.kind.articulationCurve',
  'text-staff': 'debugger.collisions.kind.textStaff',
  'lyric-object': 'debugger.collisions.kind.lyricObject',
  'dynamic-object': 'debugger.collisions.kind.dynamicObject',
  'inter-staff': 'debugger.collisions.kind.interStaff',
};

/** A participant's grob type, numbered only when both sides of the finding are the same type and
 * the type alone would name neither. */
function participantName(
  participants: readonly traceCollisionsResult.GrobIdDto[],
  index: number,
): string {
  const type = participants[index]?.['grob-type'] ?? '';
  const shared = participants.filter((participant) => participant['grob-type'] === type).length > 1;
  return shared ? `${type} (${String(index + 1)})` : type;
}

/**
 * A collision's severity, in the vocabulary the rest of the workbench already uses for severity —
 * the same chip the Build Manager tints a build outcome with and the Problems panel tints a
 * diagnostic with. It was rendering as the raw lowercase word (`high`, `medium`, `low`, `info`),
 * which is the one column a reader scans this table by and the only one with no visual weight at
 * all. The word stays: the chip carries it, so severity is never colour alone.
 */
const SEVERITY_TONE: Record<traceCollisionsResult.CollisionSeverityDto, StatusChipTone> = {
  high: 'error',
  medium: 'warning',
  low: 'info',
  info: 'neutral',
};

type Translate = (key: string) => string;

function kindLabel(t: Translate, kind: traceCollisionsResult.CollisionKindDto): string {
  return kind.kind === 'other' ? `${kind.left} / ${kind.right}` : t(KIND_LABEL_KEYS[kind.kind]);
}

/** The completeness cell's tooltip: the same label the chip shows, plus the backend's own
 * specifics when it has any (`completenessDetail`), so a clipped chip still says what it means. */
function completenessTitle(label: string, detail: string | undefined): string {
  return detail ? `${label}: ${detail}` : label;
}

/**
 * Widths, not the `1fr`-each default (`design-system/primitives/Table.tsx`): eight equal columns
 * gave a three-character severity exactly as much room as a pair of grob context paths, which is
 * what made every long `Participants`/`Responsible` value wrap out of its own row. Fixed pixels
 * for the columns whose content has a known short shape, `fr` shares (with a floor) for the two
 * that hold arbitrarily long grob labels, and a floor everywhere else — so a panel too narrow for
 * the sum scrolls sideways instead of shredding every column at once.
 */
const COLUMN_LAYOUT: Record<string, Omit<TableColumn, 'id' | 'label'>> = {
  // Retuned once the table was finally rendered with findings in it: the fixed columns summed to
  // more than a docked panel's width, so the two `fr` columns hit their floors and the whole table
  // scrolled sideways — hiding the per-participant actions at the far right, which is the one
  // column a reader needs to reach. Severity is wider because it now holds a chip rather than a
  // bare word (`⚠ medium` was clipped to `mediu`); actions is narrower because those buttons are
  // icon-plus-ordinal, not labels.
  severity: { width: 96 },
  contact: { width: 96 },
  kind: { width: 168, minWidth: 96 },
  penetration: { width: 104, align: 'end' },
  participants: { width: '2fr', minWidth: 150 },
  responsible: { width: '1fr', minWidth: 120 },
  completeness: { width: 112 },
  actions: { width: 56, isLabelHidden: true },
};

function column(id: keyof typeof COLUMN_LAYOUT, label: string): TableColumn {
  return { id, label, ...COLUMN_LAYOUT[id] };
}

export function CollisionsPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const history = useBuildStore((store) => store.history);
  const buildError = useBuildStore((store) => store.error);

  const buildId = useCollisionsStore((store) => store.buildId);
  const setBuildId = useCollisionsStore((store) => store.setBuildId);
  const filters = useCollisionsStore((store) => store.filters);
  const setFilters = useCollisionsStore((store) => store.setFilters);
  const status = useCollisionsStore((store) => store.status);
  const findings = useCollisionsStore((store) => store.findings);
  const runQuery = useCollisionsStore((store) => store.runQuery);

  const [pageInput, setPageInput] = useState('');
  const [proximityInput, setProximityInput] = useState('');

  const instrumented = useMemo(() => mostRecentInstrumentedBuild(history), [history]);

  useEffect(() => {
    setBuildId(instrumented?.id ?? null);
  }, [instrumented?.id, setBuildId]);

  useEffect(() => {
    if (buildId && client) {
      void runQuery(client);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [buildId, filters, client]);

  const handleApplyFilters = (): void => {
    const next: CollisionsFilters = { ...filters };
    next.page = pageInput.trim() ? Number(pageInput) : undefined;
    next.proximityThreshold = proximityInput.trim() ? Number(proximityInput) : undefined;
    setFilters(next);
  };

  const handleJumpToGrob = (id: traceCollisionsResult.GrobIdDto): void => {
    if (!buildId || !client) {
      return;
    }
    void revealGrobInInspector(client, buildId, id);
  };

  const handleJumpToSource = (id: traceCollisionsResult.GrobIdDto): void => {
    if (!client || !lsp || !root || !activeGroupId || !buildId) {
      return;
    }
    void openGrobAtSource(client, lsp, root, buildId, id, activeGroupId);
  };

  const rows: TableRow[] = findings.map((finding, index) => ({
    id: String(index),
    cells: {
      severity: (
        <StatusChip
          tone={SEVERITY_TONE[finding.severity]}
          label={t(SEVERITY_LABEL_KEYS[finding.severity])}
        />
      ),
      contact: t(CONTACT_LABEL_KEYS[finding.contact]),
      kind: kindLabel(t, finding.kind),
      penetration: finding.penetration.toFixed(3),
      // The two grob types, which is what tells one finding from another at this width; the full
      // context path of each is the tooltip.
      participants: (
        <span title={finding.participants.map(grobIdLabel).join('  ↔  ')}>
          {finding.participants.map((participant) => participant['grob-type']).join(' ↔ ')}
        </span>
      ),
      responsible: finding.responsible ? (
        <span title={grobIdLabel(finding.responsible)}>{finding.responsible['grob-type']}</span>
      ) : (
        t('debugger.collisions.noResponsible')
      ),
      // `StatusChip`'s own expandable detail is deliberately not used here: a virtualised row is
      // laid out at exactly one `rowHeight`, so an inline expansion has nowhere to go but on top
      // of the row below it. The same backend-supplied specifics ride along as the cell's own
      // tooltip instead — dropped nowhere, guessed at nowhere.
      // Words only where a finding is short of complete: "Complete" on every row said nothing.
      // The column still names the state for assistive technology.
      completeness:
        finding.completeness.kind === 'complete' ? (
          <span className="lf-visually-hidden">{completenessLabel(t, finding.completeness)}</span>
        ) : (
            <span
              className="lf-collisions__completeness"
              title={completenessTitle(
                completenessLabel(t, finding.completeness),
                completenessDetail(finding.completeness),
              )}
            >
              <StatusChip
                tone={analysisCompletenessToEvidence(finding.completeness)}
                label={completenessLabel(t, finding.completeness)}
              />
            </span>
        ),
      // One menu, whose entries say what they open. Four numbered glyphs in a row fitted the
      // width and told a reader nothing about which participant any of them meant.
      actions: (
        <Menu
          icon="more-actions"
          label={t('debugger.collisions.rowActions', {
            participants: finding.participants.map((participant) => participant['grob-type']).join(', '),
          })}
          items={finding.participants.flatMap((participant, participantIndex) => {
            const grob = participantName(finding.participants, participantIndex);
            return [
              {
                id: `inspect-${String(participantIndex)}`,
                label: t('debugger.collisions.jumpToGrob', { grob }),
                isSeparatorBefore: participantIndex > 0,
                onAction: () => { handleJumpToGrob(participant); },
              },
              {
                id: `source-${String(participantIndex)}`,
                label: t('debugger.collisions.jumpToSource', { grob }),
                onAction: () => { handleJumpToSource(participant); },
              },
            ];
          })}
        />
      ),
    },
  }));

  if (!buildId) {
    return (
      <div className="lf-collisions lf-collisions--empty">
        <InspectionActivity
          fallback={
            <EmptyState
              icon="alert-triangle"
              message={t('debugger.collisions.noInstrumentedData')}
              action={<RebuildWithInspectionAction />}
            />
          }
        />
        {buildError ? (
          <p className="lf-collisions__error" role="alert">
            {t('build.manager.error', { message: buildError.message })}
          </p>
        ) : null}
      </div>
    );
  }

  return (
    <div className="lf-collisions">
      <div className="lf-panel-toolbar lf-collisions__filters">
        <Input
          variant="bare"
          label={t('debugger.collisions.filterPage')}
          placeholder={t('debugger.collisions.filterPage')}
          value={pageInput}
          onChange={setPageInput}
        />
        <Input
          variant="bare"
          label={t('debugger.collisions.filterProximity')}
          placeholder={t('debugger.collisions.filterProximity')}
          value={proximityInput}
          onChange={setProximityInput}
        />
        <Select
          variant="bare"
          label={t('debugger.collisions.filterSeverity')}
          items={[
            { id: '', label: t('debugger.collisions.severity.any') },
            ...(['high', 'medium', 'low', 'info'] as const).map((severity) => ({
              id: severity,
              label: t(SEVERITY_LABEL_KEYS[severity]),
            })),
          ]}
          value={filters.severity ?? ''}
          onChange={(key) => {
            const value = String(key);
            setFilters({
              ...filters,
              severity: (value || undefined) as traceCollisionsResult.CollisionSeverityDto | undefined,
            });
          }}
        />
        <Select
          variant="bare"
          label={t('debugger.collisions.filterAxis')}
          items={[
            { id: 'vertical', label: t('debugger.collisions.axis.vertical') },
            { id: 'horizontal', label: t('debugger.collisions.axis.horizontal') },
          ]}
          value={filters.axis ?? 'vertical'}
          onChange={(key) => {
            setFilters({ ...filters, axis: key as CollisionsFilters['axis'] });
          }}
        />
        <Button variant="ghost" size="sm" onPress={handleApplyFilters}>{t('debugger.collisions.applyFilters')}</Button>
        {/* Conformance fix: previously reachable only from the empty state before any
            instrumented build existed — once one did, there was no way to ask for a fresh one
            after editing the score. */}
        <RebuildWithInspectionAction variant="ghost" size="sm" />
      </div>
      <div className="lf-collisions__activity">
        <InspectionActivity />
      </div>
      {buildError ? (
        <p className="lf-collisions__error" role="alert">
          {t('build.manager.error', { message: buildError.message })}
        </p>
      ) : null}

      {/* The results region is the one part that scrolls: the filter bar stays put, and the
          virtualised table measures against a container with a real, bounded height rather than
          against a panel that grows with its own content. */}
      <div className="lf-collisions__results">
        {status === 'loading' ? (
          <p>{t('debugger.collisions.loading')}</p>
        ) : findings.length === 0 ? (
          <EmptyState icon="alert-triangle" message={t('debugger.collisions.empty')} />
        ) : (
          <Table
            aria-label={t('debugger.collisions.resultsTable')}
            rowHeight={30}
            columns={[
              column('severity', t('debugger.collisions.columnSeverity')),
              column('contact', t('debugger.collisions.columnContact')),
              column('kind', t('debugger.collisions.columnKind')),
              column('penetration', t('debugger.collisions.columnPenetration')),
              column('participants', t('debugger.collisions.columnParticipants')),
              column('responsible', t('debugger.collisions.columnResponsible')),
              column('completeness', t('debugger.collisions.columnCompleteness')),
              column('actions', t('debugger.collisions.columnActions')),
            ]}
            rows={rows}
          />
        )}
      </div>
    </div>
  );
}
