// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Artifact Manager: one target-aware view of everything this project
 * has produced, with the provenance of each output and the actions this build can actually perform
 * on it.
 *
 * # Provenance is the point
 *
 * An artifact used to reach the user only as a page in the preview: there was no
 * surface that said *which* target, profile and LilyPond produced a file, or whether a later build
 * had superseded it. Every column here answers one of those, because `artifact/list` reads the
 * session's build history rather than scanning the output directory — a scan sees files and would
 * have to guess.
 *
 * # An action this build cannot perform is not offered
 *
 * Reveal, open-externally, export and print each need a capability grant
 * (`apps/lilyforge/src-tauri/capabilities/default.json`), and a process with no native side — the
 * WebSocket server, a test harness — has none of them. `usePlatformStore.capabilities` is consulted
 * before a menu item is built, so such an action is *absent*, never present and silently inert.
 * That rule is applied at the one place that offers these actions.
 *
 * # Clean previews before it deletes
 *
 * `artifact/clean`'s first call always previews; the confirmation names the directory, the files
 * and the bytes the backend itself reported. A confirmation dialog with nothing concrete in it is
 * not a confirmation, and this is derived output, which is recoverable — but only by rebuilding.
 */

import { useCallback, useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import type { artifactCleanResult } from '@lilyforge/lilybridge-client';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import {
  Button,
  Checkbox,
  Menu,
  Select,
  Table,
  type TableColumn,
  type TableRow,
} from '../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../design-system/composites/index.js';
import { ConfirmDialog } from '../editor/sync/ConfirmDialog.js';
import { log } from '../log.js';
import { jumpToPreviewPage } from '../navigation/jumps.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { usePlaybackStore } from '../playback/playbackStore.js';
import { useArtifactStore, type ArtifactRecord } from '../stores/artifactStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useOutputUiStore } from '../stores/outputUiStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { usePlatformStore } from '../stores/platformStore.js';
import { useTargetStore } from '../stores/targetStore.js';
import { useSpacingStore } from '../debugger/spacing/spacingStore.js';
import {
  artifactActions,
  artifactTarget,
  canCompare,
  formatSize,
  isPreviewable,
  kindLabel,
  resolveArtifactPath,
} from './artifactActions.js';
import './ArtifactManagerPanel.css';

/** The table's shape. Widths are fixed for every bounded value and shares for the two that are
 * not — a file name and a target's own name — so a long entry-point name never squeezes the
 * columns that answer *when* and *with what*, which is what the panel exists to say. */
function columns(t: (key: string) => string): readonly TableColumn[] {
  return [
    { id: 'name', label: t('artifacts.columnName'), width: '2fr', minWidth: 160 },
    { id: 'kind', label: t('artifacts.columnKind'), width: 110 },
    { id: 'target', label: t('artifacts.columnTarget'), width: '1.5fr', minWidth: 120 },
    { id: 'toolchain', label: t('artifacts.columnToolchain'), width: 110 },
    { id: 'built', label: t('artifacts.columnBuilt'), width: 150 },
    { id: 'size', label: t('artifacts.columnSize'), width: 90, align: 'end' },
    { id: 'diagnostics', label: t('artifacts.columnDiagnostics'), width: 110, align: 'end' },
    { id: 'state', label: t('artifacts.columnState'), width: 130 },
    { id: 'actions', label: t('artifacts.rowActions'), width: 44 },
  ];
}

export function ArtifactManagerPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const status = useArtifactStore((store) => store.status);
  const artifacts = useArtifactStore((store) => store.artifacts);
  const total = useArtifactStore((store) => store.total);
  const outputDir = useArtifactStore((store) => store.outputDir);
  const filters = useArtifactStore((store) => store.filters);
  const setFilters = useArtifactStore((store) => store.setFilters);
  const load = useArtifactStore((store) => store.load);
  const clean = useArtifactStore((store) => store.clean);
  const targets = useTargetStore((store) => store.targets);
  const history = useBuildStore((store) => store.history);
  const capabilities = usePlatformStore((store) => store.capabilities);
  const reveal = usePlatformStore((store) => store.reveal);
  const openExternal = usePlatformStore((store) => store.openExternal);
  const print = usePlatformStore((store) => store.print);
  const exportTo = usePlatformStore((store) => store.exportTo);

  /** The first of a pair for the geometry comparison, or `null`. Two clicks, not a multi-select
   * table: comparison is the only action here that takes two rows, and a selection model whose
   * only purpose is one action is a mode the user has to know about. */
  const [compareFrom, setCompareFrom] = useState<ArtifactRecord | null>(null);
  const [cleanPreview, setCleanPreview] = useState<artifactCleanResult.ArtifactCleanResultDto | null>(
    null,
  );

  const refresh = useCallback(() => {
    if (client) {
      void load(client);
    }
  }, [client, load]);

  useEffect(() => {
    refresh();
  }, [refresh, filters]);

  useEffect(() => {
    if (!client) {
      return;
    }
    // A finished build produces artifacts and supersedes older ones, so the table follows the
    // queue rather than making the user press Refresh to see what they just built.
    return client.onEvent((event) => {
      if (event.topic === 'build/finished' || event.topic === 'build/queue-changed') {
        refresh();
      }
    });
  }, [client, refresh]);

  const copyPath = useCallback(
    (record: ArtifactRecord) => {
      if (!client) {
        return;
      }
      void resolveArtifactPath(client, record)
        .then(async (path) => {
          if (!path) {
            useNotificationsStore.getState().push({
              level: 'warning',
              title: t('artifacts.gone'),
              message: record.name,
            });
            return;
          }
          await navigator.clipboard.writeText(path);
        })
        .catch((error: unknown) => {
          log.error('artifacts', 'could not copy the artifact path', error);
        });
    },
    [client, t],
  );

  const compare = useCallback(
    (record: ArtifactRecord) => {
      if (!compareFrom) {
        setCompareFrom(record);
        return;
      }
      if (!canCompare(compareFrom, record)) {
        useNotificationsStore.getState().push({
          level: 'warning',
          title: t('artifacts.compareIncompatible'),
          message: t('artifacts.compareIncompatibleHint'),
        });
        setCompareFrom(null);
        return;
      }
      // Routed into the diff surface that already exists (`debugger/spacing`), rather than a
      // second one here — the design says "through the existing diff engine", and the panel that renders
      // its result is the one that already knows what `grobtrace::diff` can and cannot claim.
      useSpacingStore.getState().setBuildId(compareFrom['build-id']);
      useSpacingStore.getState().setCompareWith(record['build-id']);
      setCompareFrom(null);
      focusWorkbenchPanel('spacing');
    },
    [compareFrom, t],
  );

  // Which builds the session still has a log for. A build evicted from history can no longer be
  // shown, and offering a link that would open a *different* build's log is worse than no link.
  const knownBuilds = useMemo(() => new Set(history.map((entry) => entry.id)), [history]);

  const rows = useMemo<TableRow[]>(
    () =>
      artifacts.map((record) => {
        const target = artifactTarget(record);
        const previewable = isPreviewable(record);
        return {
          id: record.id,
          cells: {
            name: <span className="lf-artifacts__name" title={record.name}>{record.name}</span>,
            kind: kindLabel(t, record),
            target: (
              <span title={record['target-id']}>
                {record['entry-name']} · {record.profile}
                {record.role ? ` · ${record.role}` : ''}
              </span>
            ),
            toolchain: <span title={record['toolchain-binary']}>{record['toolchain-version']}</span>,
            built: new Date(record['built-at-unix-ms']).toLocaleString(),
            size: formatSize(record.size),
            // The producing build's diagnostic count, so a row that looks wrong says at a glance
            // whether the build had something to say about it. Zero reads as a dash rather than a
            // `0`: a column of zeroes is noise, and the interesting rows are the others.
            diagnostics:
              record['diagnostic-count'] > 0 ? String(record['diagnostic-count']) : '—',
            state: <StatusChip {...stateChip(t, record)} />,
            actions: (
              <Menu
                icon="more-actions"
                label={t('artifacts.rowActions')}
                items={artifactActions(t, {
                  onPreview: previewable
                    ? () => {
                        focusWorkbenchPanel('previewArea');
                        void jumpToPreviewPage(
                          record['target-id'],
                          record.kind.kind === 'page' ? record.kind.number : 1,
                          0,
                        );
                      }
                    : undefined,
                  onOpenExternally: capabilities.openExternal
                    ? () => { void openExternal(target); }
                    : undefined,
                  onReveal: capabilities.reveal ? () => { void reveal(target); } : undefined,
                  onPrint:
                    capabilities.print && previewable ? () => { void print(target); } : undefined,
                  onCopyPath: () => { copyPath(record); },
                  onExport:
                    capabilities.export && client
                      ? () => { void exportTo(client, target, record.name); }
                      : undefined,
                  onCompare: previewable ? () => { compare(record); } : undefined,
                  // A MIDI file of a build still in history plays in the
                  // transport. Its score is its place among that build's MIDI files, in the order
                  // `lilybuild` confirmed them.
                  onPlay:
                    record.kind.kind === 'midi' && client && record.state === 'current' && knownBuilds.has(record['build-id'])
                      ? () => {
                          const build = history.find((entry) => entry.id === record['build-id']);
                          const midi = build?.outcome.artifacts.filter((artifact) => artifact.kind.kind === 'midi') ?? [];
                          const score = Math.max(0, midi.findIndex((artifact) => artifact.id === record.id));
                          focusWorkbenchPanel('playback');
                          void usePlaybackStore.getState().open(client, record['build-id'], score);
                        }
                      : undefined,
                  onShowLog: knownBuilds.has(record['build-id'])
                    ? () => {
                        useOutputUiStore.getState().show(record['build-id']);
                        focusWorkbenchPanel('bottomPanel');
                      }
                    : undefined,
                })}
              />
            ),
          },
        };
      }),
    [
      artifacts,
      t,
      capabilities,
      client,
      reveal,
      openExternal,
      print,
      exportTo,
      copyPath,
      compare,
      knownBuilds,
      history,
    ],
  );

  const targetOptions = useMemo(
    () => [
      { id: '', label: t('artifacts.allTargets') },
      ...targets.map((target) => ({ id: target.id, label: target.name })),
    ],
    [targets, t],
  );

  return (
    <div className="lf-artifacts">
      <div
        className="lf-panel-toolbar lf-artifacts__toolbar"
        role="group"
        aria-label={t('artifacts.filters')}
      >
        <Select
          variant="bare"
          label={t('artifacts.target')}
          items={targetOptions}
          value={filters.targetId ?? ''}
          onChange={(key) => { setFilters({ targetId: String(key) === '' ? null : String(key) }); }}
        />
        <Checkbox
          className="lf-artifacts__toggle"
          isSelected={filters.includeSuperseded}
          onChange={(checked) => { setFilters({ includeSuperseded: checked }); }}
          label={t('artifacts.includeSuperseded')}
        />
        <Button variant="ghost" size="sm" onPress={refresh}>
          {t('artifacts.refresh')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          isDisabled={!client}
          onPress={() => {
            if (!client) {
              return;
            }
            // Always preview first: the backend's own contract, and what makes the confirmation
            // below name real files rather than a category.
            void clean(client, { 'target-id': filters.targetId, apply: false }).then((preview) => {
              setCleanPreview(preview);
            });
          }}
        >
          {t('artifacts.clean')}
        </Button>
        {compareFrom ? (
          <span className="lf-artifacts__pending" role="status">
            {t('artifacts.comparePending', { name: compareFrom.name })}
            <Button variant="ghost" size="sm" onPress={() => { setCompareFrom(null); }}>
              {t('common.cancel')}
            </Button>
          </span>
        ) : null}
      </div>

      {artifacts.length === 0 ? (
        <EmptyState
          icon="file-output"
          message={t(status === 'loading' ? 'artifacts.loading' : 'artifacts.empty')}
          hint={t('artifacts.emptyHint')}
        />
      ) : (
        <>
          <Table
            aria-label={t('shell.artifacts.title')}
            columns={columns(t)}
            rows={rows}
            className="lf-artifacts__table"
          />
          {total > artifacts.length ? (
            <p className="lf-artifacts__note" role="status">
              {t('artifacts.truncated', { shown: artifacts.length, total })}
            </p>
          ) : null}
        </>
      )}

      <ConfirmDialog
        isOpen={cleanPreview !== null}
        title={t('artifacts.cleanTitle')}
        message={
          cleanPreview
            ? t('artifacts.cleanMessage', {
                count: cleanPreview.removed.length,
                size: formatSize(cleanPreview.bytes),
                directory: cleanPreview['output-dir'] ?? outputDir ?? '',
              })
            : ''
        }
        confirmLabel={t('artifacts.cleanConfirm')}
        cancelLabel={t('common.cancel')}
        onCancel={() => { setCleanPreview(null); }}
        onConfirm={() => {
          setCleanPreview(null);
          if (!client) {
            return;
          }
          void clean(client, { 'target-id': filters.targetId, apply: true }).then((result) => {
            if (result) {
              useNotificationsStore.getState().push({
                level: 'info',
                title: t('artifacts.cleaned'),
                message: t('artifacts.cleanedDetail', {
                  count: result.removed.length,
                  size: formatSize(result.bytes),
                }),
              });
            }
            refresh();
          });
        }}
      />
    </div>
  );
}

/** How an artifact's state reads. `superseded` is not a warning — a newer build of the same target
 * exists, which is the ordinary result of building twice — but `missing` is: the row names a file
 * that has been cleaned or deleted, and every action on it will fail. */
function stateChip(
  t: (key: string) => string,
  record: ArtifactRecord,
): { tone: 'success' | 'info' | 'warning'; label: string } {
  switch (record.state) {
    case 'current':
      return { tone: 'success', label: t('artifacts.state.current') };
    case 'superseded':
      return { tone: 'info', label: t('artifacts.state.superseded') };
    case 'missing':
    default:
      return { tone: 'warning', label: t('artifacts.state.missing') };
  }
}
