// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Build Manager:
 * choose what to build, start it, watch the queue with live progress, cancel an entry, browse
 * history by target, and toggle auto-build-on-save.
 *
 * # What it offers, and why
 *
 * - **The target selector.** `BuildRunParamsDto.entry` had existed since the build panels and no IDE
 *   surface ever set it, so only a project's *default* entry point could be built — on
 *   `fixtures/projects/manifest-full`, "Violin part" was declared and unbuildable.
 *   The names that reached the frontend were never displayed either.
 * - **The profile list comes from the project.** It was a four-element array literal in this file,
 *   so a manifest's own `[build.profiles.draft]` was unreachable from the IDE and its
 *   `default-profile` was ignored. It is now `target/list`'s answer, computed by
 *   `lilyproject::target::available_profiles` against the resolved project.
 * - **A one-build toolchain override.** This panel's own module doc used to say the IDE offered no
 *   toolchain override because "`lilyforge build` itself has no `--lilypond`/toolchain override
 *   flag". **That was wrong**: `--lilypond` is a global flag and has always applied to `build`
 *   (`docs/CLI.md` §2), so the IDE was the *narrower* surface, not the faithful one.
 * The override is now offered, it persists nothing, and
 *   making it persistent is the Toolchain Manager's job.
 * - **History is filterable by target**, so an unrelated part finishing later never buries the
 *   full score's own result.
 */

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import type { buildQueue } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { useTargetStore, decomposeTargetId, findTarget } from '../../stores/targetStore.js';
import { useToolchainManagerStore } from '../../stores/toolchainManagerStore.js';
import { Button, Checkbox, Select } from '../../design-system/primitives/index.js';
import { EmptyState, StatusChip } from '../../design-system/composites/index.js';
import { statusLabel, statusTone } from '../statusPresentation.js';
import { withTrustConfirmation } from '../../trust/withTrustConfirmation.js';
import { phaseLabel } from '../phaseLabel.js';
import './BuildManagerPanel.css';

function formatDuration(ms: number): string {
  if (ms < 1000) {
    return `${String(ms)}ms`;
  }
  return `${(ms / 1000).toFixed(1)}s`;
}

function matchesFilter(entry: buildQueue.BuildHistoryEntryDto, filter: string): boolean {
  if (filter === 'all') {
    return true;
  }
  const succeeded = entry.outcome.status.status === 'succeeded' || entry.outcome.status.status === 'succeeded-with-warnings';
  return filter === 'succeeded' ? succeeded : !succeeded;
}

export function BuildManagerPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const queue = useBuildStore((store) => store.queue);
  const history = useBuildStore((store) => store.history);
  const progress = useBuildStore((store) => store.progress);
  const toolchains = useBuildStore((store) => store.toolchains);
  const autoBuild = useBuildStore((store) => store.autoBuild);
  const buildError = useBuildStore((store) => store.error);
  const init = useBuildStore((store) => store.init);
  const run = useBuildStore((store) => store.run);
  const buildMany = useBuildStore((store) => store.buildMany);
  const cancel = useBuildStore((store) => store.cancel);
  const loadToolchains = useBuildStore((store) => store.loadToolchains);
  const setAutoBuild = useBuildStore((store) => store.setAutoBuild);

  const targets = useTargetStore((store) => store.targets);
  const profiles = useTargetStore((store) => store.profiles);
  const activeTargetId = useTargetStore((store) => store.activeTargetId);
  const setActiveTarget = useTargetStore((store) => store.setActiveTarget);
  const setProfile = useTargetStore((store) => store.setProfile);
  const loadTargets = useTargetStore((store) => store.load);
  const openToolchainManager = useToolchainManagerStore((store) => store.open);

  const [historyFilter, setHistoryFilter] = useState('all');
  const [targetFilter, setTargetFilter] = useState('all');
  const [expandedId, setExpandedId] = useState<string | null>(null);
  /** A one-build override, never persisted. `''` means "the resolved one". */
  const [overrideBinary, setOverrideBinary] = useState('');

  useEffect(() => {
    if (!bridgeClient) {
      return;
    }
    init(bridgeClient);
    void loadToolchains(bridgeClient);
    void loadTargets(bridgeClient);
  }, [bridgeClient, init, loadToolchains, loadTargets]);

  if (!bridgeClient) {
    return <EmptyState icon="hammer" message={t('build.manager.noProject')} />;
  }

  const activeTarget = findTarget({ targets }, activeTargetId);
  const activeProfile = activeTargetId ? decomposeTargetId(activeTargetId)?.profile : undefined;
  const filteredHistory = history.filter(
    (entry) =>
      matchesFilter(entry, historyFilter)
      && (targetFilter === 'all' || entry['target-id'] === targetFilter),
  );

  /** Every distinct target this session's history mentions, for the history filter. */
  const historyTargets = [...new Set(history.map((entry) => entry['target-id']))].filter(Boolean);

  return (
    <div className="lf-build-manager">
      <div className="lf-panel-toolbar lf-build-manager__toolbar">
        {/* Every entry point, by its declared name, with the role the
            manifest gives it. An unavailable target stays in the list and says why rather than
            vanishing — a target that silently disappeared would look like a bug in the project. */}
        <Select
          variant="bare"
          label={t('build.manager.target')}
          items={
            targets.length > 0
              ? targets.map((target) => ({
                  id: target.id,
                  label: target.role ? `${target.name} (${target.role})` : target.name,
                }))
              : [{ id: '', label: t('build.manager.targetNone') }]
          }
          value={activeTargetId ?? ''}
          onChange={(key) => { setActiveTarget(String(key) || null); }}
        />
        {/* The project's own profiles, not a fixed list. A profile belongs to a
            target: with none chosen there is nothing to show, and an empty trigger says nothing. */}
        {activeProfile !== undefined ? (
          <Select
            variant="bare"
            label={t('build.manager.profile')}
            items={profiles.map((profile) => ({ id: profile, label: profile }))}
            value={activeProfile}
            onChange={(key) => { void setProfile(bridgeClient, String(key)); }}
          />
        ) : null}
        <Button
          variant="primary"
          size="sm"
          isDisabled={activeTarget !== undefined && !activeTarget.available}
          onPress={() => {
            // A trust refusal the user declines, or any other failure `run` throws, must still
            // reach the screen — swallowing it here would recreate the exact "click did nothing"
            // bug this catch exists to fix.
            withTrustConfirmation(t('build.manager.start'), (trust) =>
              run(bridgeClient, {
                entry: activeTargetId ? decomposeTargetId(activeTargetId)?.entry : undefined,
                profile: activeProfile,
                target: activeTargetId ?? undefined,
                toolchain: overrideBinary || undefined,
                trust,
              }),
            ).catch(() => {
              // `run` already recorded the failure in `store.error`, rendered below.
            });
          }}
        >
          {t('build.manager.start')}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          isDisabled={targets.length === 0}
          onPress={() => {
            withTrustConfirmation(t('build.manager.buildAll'), (trust) =>
              buildMany(bridgeClient, { trust, toolchain: overrideBinary || undefined }),
            ).catch(() => {
              // As above.
            });
          }}
        >
          {t('build.manager.buildAll')}
        </Button>
        <Checkbox
          className="lf-build-manager__toggle"
          isSelected={autoBuild}
          onChange={(checked) => { void setAutoBuild(bridgeClient, checked); }}
          label={t('build.manager.autoBuild')}
        />
        {/* One build, this LilyPond, nothing persisted. The route to making it
            stick is the Toolchain Manager, which is one control away rather than somewhere else
            entirely. */}
        <Select
          variant="bare"
          label={t('build.manager.toolchainOverride')}
          items={[
            { id: '', label: t('build.manager.toolchainDefault') },
            ...toolchains.map((toolchain) => ({
              id: toolchain.binary,
              label: t('shell.statusBar.toolchain.label', { version: toolchain.version }),
            })),
          ]}
          value={overrideBinary}
          onChange={(key) => { setOverrideBinary(String(key)); }}
        />
        <Button
          variant="ghost"
          size="sm"
          onPress={() => {
            openToolchainManager({
              binary: overrideBinary || undefined,
              target: activeTargetId ?? undefined,
            });
          }}
        >
          {t('build.manager.manageToolchains')}
        </Button>
      </div>

      {activeTarget && !activeTarget.available ? (
        <p className="lf-build-manager__error" role="alert">
          {activeTarget.unavailable.map((reason) => reason.message).join('; ')}
        </p>
      ) : null}

      {buildError ? (
        <p className="lf-build-manager__error" role="alert">
          {t('build.manager.error', { message: buildError.message })}
        </p>
      ) : null}

      <section className="lf-build-manager__section">
        <h3 className="lf-build-manager__heading lf-label-micro">{t('build.manager.queue.title')}</h3>
        {queue.length === 0 ? (
          <EmptyState variant="inline" message={t('build.manager.queue.empty')} />
        ) : (
          <ul className="lf-build-manager__queue-list">
            {queue.map((entry) => {
              const entryProgress = progress[entry.id];
              return (
                <li key={entry.id} className="lf-build-manager__queue-row" data-state={entry.state}>
                  <span className="lf-build-manager__target">{entry['entry-name']}</span>
                  <span className="lf-build-manager__profile">{entry.profile}</span>
                  <StatusChip
                    tone={entry.state === 'running' ? 'info' : 'neutral'}
                    label={entry.state === 'running' ? t('build.manager.state.running') : t('build.manager.state.queued')}
                  />
                  {entryProgress ? (
                    <span className="lf-build-manager__phase">{phaseLabel(t, entryProgress.phase)}</span>
                  ) : null}
                  <Button variant="ghost" onPress={() => { void cancel(bridgeClient, entry.id); }}>
                    {t('build.manager.cancel')}
                  </Button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="lf-build-manager__section">
        <div className="lf-build-manager__history-header">
          <h3 className="lf-build-manager__heading lf-label-micro">{t('build.manager.history.title')}</h3>
          {historyTargets.length > 1 ? (
            <Select
              variant="bare"
              label={t('build.manager.historyTarget')}
              items={[
                { id: 'all', label: t('build.manager.filterTarget') },
                ...historyTargets.map((id) => ({
                  id,
                  label: history.find((entry) => entry['target-id'] === id)?.['entry-name'] ?? id,
                })),
              ]}
              value={targetFilter}
              onChange={(key) => { setTargetFilter(String(key)); }}
            />
          ) : null}
          <Select
            variant="bare"
            label={t('build.manager.history.filter')}
            items={[
              { id: 'all', label: t('build.manager.history.filterAll') },
              { id: 'succeeded', label: t('build.manager.history.filterSucceeded') },
              { id: 'failed', label: t('build.manager.history.filterFailed') },
            ]}
            value={historyFilter}
            onChange={(key) => { setHistoryFilter(String(key)); }}
          />
        </div>
        {filteredHistory.length === 0 ? (
          <EmptyState variant="inline" message={t('build.manager.history.empty')} />
        ) : (
          <ul className="lf-build-manager__history-list">
            {filteredHistory.map((entry) => (
              <li key={entry.id} className="lf-build-manager__history-row">
                <button
                  type="button"
                  className="lf-build-manager__history-summary"
                  onClick={() => { setExpandedId(expandedId === entry.id ? null : entry.id); }}
                  aria-expanded={expandedId === entry.id}
                >
                  <StatusChip tone={statusTone(entry.outcome.status)} label={statusLabel(t, entry.outcome.status)} />
                  <span className="lf-build-manager__target">{entry['entry-name']}</span>
                  <span className="lf-build-manager__profile">{entry.profile}</span>
                  <span className="lf-build-manager__duration">{formatDuration(entry['duration-ms'])}</span>
                </button>
                {expandedId === entry.id ? (
                  <div className="lf-build-manager__history-detail">
                    <p>{t('build.manager.history.diagnosticCount', { count: entry.outcome.diagnostics.length })}</p>
                    <p>{t('build.manager.history.artifactCount', { count: entry.outcome.artifacts.length })}</p>
                    {entry.outcome.status.status === 'not-run' ? <p>{entry.outcome.status.reason}</p> : null}
                    {/* Which LilyPond this build actually used, and whether that was the one
                        anybody asked for. A pinned installation that moved produced *this* build from a
                        different binary, and the history row says so. */}
                    <p>
                      {entry.toolchain.version} · <code>{entry.toolchain.binary}</code>
                      {entry.toolchain['had-unresolved-binding'] || entry.toolchain['is-fallback'] ? (
                        <> ({t('build.manager.fallbackUsed')})</>
                      ) : null}
                    </p>
                  </div>
                ) : null}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
