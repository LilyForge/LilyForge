// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The score preview panel: picks the build to show (the most
 * recent history entry with at least one SVG artifact — the Build Manager's own history, from
 * the build panels), hosts the zoom/layout toolbar, wires point-and-click's cursor-driven half
 * (`usePointClickSync`), and hands the rest to `pages/PreviewPages.tsx`.
 *
 * The incremental update lives here: when the shown build's id changes to a *newer* history
 * entry (a rebuild of the same target, not the user switching to a different, older build by
 * hand — this panel offers no such picker, so in practice this only ever fires for "a build just
 * finished"), the previous scroll position is remapped by `remapScrollPosition` before the new
 * build's pages take over, and zoom/layout-mode carry across untouched (they are not page-count-
 * dependent at all).
 *
 * # Target scoping
 *
 * The build shown is the most recent one **of the selected target**, not the most recent one of
 * anything: building a part while looking at the full score no longer replaces the full score on
 * screen merely because the part finished later. Zoom, layout, scroll and the sync toggle are
 * persisted per target too, so switching back restores what that target looked like.
 */

import { useEffect, useMemo, useRef } from 'react';
import { Dialog as AriaDialog, DialogTrigger, Popover } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useLspClient } from '../editor/lsp/LspClientContext.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useLayoutStore } from '../stores/layoutStore.js';
import { useTargetStore } from '../stores/targetStore.js';
import { Button, SegmentedControl, Select, ToggleButton } from '../design-system/primitives/index.js';
import { ICONS, type IconName } from '../design-system/icons.js';
import { OverlayLegend } from '../overlay/legend/OverlayLegend.js';
import { usePreviewStore, parsePreviewSession, type FitMode, type LayoutMode } from './previewStore.js';
import { usePointClickSync } from './pointclick/usePointClickSync.js';
import { remapScrollPosition } from './pages/remapScrollPosition.js';
import { PreviewPages } from './pages/PreviewPages.js';
import { goToPage } from './pages/pageNavigation.js';
import { scorePageIndices } from './pages/scorePages.js';
import { EmptyState } from '../design-system/composites/index.js';
import './PreviewPanel.css';

/**
 * The key every earlier session wrote its single preview slot under.
 *
 * Read on hydration when the target's own key has nothing yet, so a session saved by an
 * earlier version keeps its zoom and layout instead of silently resetting; never written again. See
 * `stores/layoutStore.ts`'s `LayoutState.previewSessions` doc for the whole migration.
 */
const LEGACY_SESSION_KEY = '';

/** How long after the last zoom/layout/sync change to wait before persisting it — matches
 * `shell/panels/PanelHost.tsx`'s own `SAVE_DEBOUNCE_MS` for the identical "don't write on every
 * intermediate gesture tick" reasoning, applied to this panel's own session slot. */
const PERSIST_DEBOUNCE_MS = 500;

function pageCountOf(outcome: { artifacts: { format: string; kind: { kind: string } }[] }): number {
  return scorePageIndices(outcome.artifacts).length;
}

/** A toolbar option drawn as its glyph: the words stay as its accessible name and its tooltip. A
 * viewer's toolbar sits over a narrow pane, and six worded buttons took the score's own room. */
function glyph(icon: IconName, label: string): React.JSX.Element {
  const Icon = ICONS[icon];
  return (
    <span className="lf-preview-panel__glyph" title={label}>
      <Icon aria-hidden="true" className="lf-preview-panel__icon" />
      <span className="lf-visually-hidden">{label}</span>
    </span>
  );
}

export function PreviewPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();
  const projectRoot = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const history = useBuildStore((store) => store.history);

  const session = usePreviewStore((store) => store.session);
  const setZoomFactor = usePreviewStore((store) => store.setZoomFactor);
  const setFitMode = usePreviewStore((store) => store.setFitMode);
  const setLayoutMode = usePreviewStore((store) => store.setLayoutMode);
  const setSyncEnabled = usePreviewStore((store) => store.setSyncEnabled);
  const setScrollPosition = usePreviewStore((store) => store.setScrollPosition);
  const hydrate = usePreviewStore((store) => store.hydrate);

  const previewSessions = useLayoutStore((store) => store.state.previewSessions);
  const setPreviewSession = useLayoutStore((store) => store.setPreviewSession);

  const targets = useTargetStore((store) => store.targets);
  const activeTargetId = useTargetStore((store) => store.activeTargetId);
  const pinnedTargetId = useTargetStore((store) => store.pinnedTargetId);
  const setActiveTarget = useTargetStore((store) => store.setActiveTarget);
  const setPinnedTarget = useTargetStore((store) => store.setPinnedTarget);
  // The pinned target when the user has pinned one, else whatever is active. Pinning is for
  // exactly the case the design names: looking at the full score while building a part.
  const shownTargetId = pinnedTargetId ?? activeTargetId;

  /**
   * The most recent build **of the target being shown**.
   *
   * This used to be "the most recent history entry with at least one SVG artifact", from any
   * target — so building a part while looking at the full score replaced the full score on screen
   * merely because the part finished later. `history` is newest-first
   * (`BuildQueueSnapshotDto`'s own doc), so the first entry matching the target is the one.
   *
   * With no target resolved at all — a project with no entry point, or a session before
   * `target/list` has answered — the old rule is the fallback rather than an empty panel: showing
   * something the user built beats showing nothing while a list loads.
   */
  const current = useMemo(() => {
    const matching = history.find(
      (entry) =>
        pageCountOf(entry.outcome) > 0
        && (shownTargetId === null || entry['target-id'] === shownTargetId),
    );
    if (matching || shownTargetId !== null) {
      return matching;
    }
    return history.find((entry) => pageCountOf(entry.outcome) > 0);
  }, [history, shownTargetId]);

  /** Where this target's view state is persisted. */
  const sessionKey = shownTargetId ?? LEGACY_SESSION_KEY;

  // Hydrate from this target's own slot, and re-hydrate when the target changes: switching to a
  // target restores *that* target's zoom, layout and scroll, which is the other half of
  // per-target view state.
  const hydratedKey = useRef<string | null>(null);
  useEffect(() => {
    if (hydratedKey.current === sessionKey) {
      return;
    }
    hydratedKey.current = sessionKey;
    // The legacy single slot is the fallback for a target that has never been viewed, so a session
    // saved by an earlier version keeps its zoom rather than silently resetting to the default.
    hydrate(
      parsePreviewSession(previewSessions[sessionKey] ?? previewSessions[LEGACY_SESSION_KEY]),
    );
    // `previewSessions` is deliberately not a dependency: it changes every time this panel
    // persists its own session a moment later, and re-hydrating from that would just be reading
    // back what was written.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sessionKey]);

  // Persist zoom/layout/sync/scroll changes, debounced, matching `PanelHost.tsx`'s own pattern.
  const persistTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    // Never persist before this target's own slot has been read: a write that raced hydration
    // would overwrite the restored zoom with the default the store still held.
    if (hydratedKey.current !== sessionKey) {
      return;
    }
    if (persistTimer.current) {
      clearTimeout(persistTimer.current);
    }
    persistTimer.current = setTimeout(() => {
      setPreviewSession(sessionKey, session, client);
    }, PERSIST_DEBOUNCE_MS);
    return () => {
      if (persistTimer.current) {
        clearTimeout(persistTimer.current);
      }
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [session, client, sessionKey]);

  // Remap scroll position across an incremental update, before the newly current build's
  // pages replace the previous ones.
  const previous = useRef<{ id: string; pageCount: number } | undefined>(undefined);
  useEffect(() => {
    if (!current) {
      return;
    }
    const newPageCount = pageCountOf(current.outcome);
    if (previous.current && previous.current.id !== current.id) {
      setScrollPosition(
        remapScrollPosition(session.scrollPosition, previous.current.pageCount, newPageCount),
      );
    }
    previous.current = { id: current.id, pageCount: newPageCount };
    // `session.scrollPosition` is deliberately not a dependency: this effect only reacts to the
    // *build* changing, and reading the position at that moment (not resubscribing to its own
    // writes) is exactly what avoids remapping on every scroll tick.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [current]);

  usePointClickSync(current?.id);

  const noBuild = (
    <EmptyState icon="eye" message={t('preview.noBuild')} hint={t('preview.noBuildHint')} />
  );

  // The empty state takes the whole panel only when there is no other target to go back to. With
  // more than one, the toolbar has to survive it: its selector is how the user leaves a target
  // that has no output yet, or whose build keeps failing.
  if (!current && targets.length <= 1) {
    return noBuild;
  }

  const fitModes: { id: FitMode; icon: IconName; label: string }[] = [
    { id: 'width', icon: 'move-horizontal', label: t('preview.zoom.fitWidth') },
    { id: 'page', icon: 'maximize', label: t('preview.zoom.fitPage') },
    { id: 'free', icon: 'zoom-in', label: t('preview.zoom.free') },
  ];
  const layoutModes: { id: LayoutMode; icon: IconName; label: string }[] = [
    { id: 'continuous', icon: 'split-rows', label: t('preview.layout.continuous') },
    { id: 'single', icon: 'file', label: t('preview.layout.single') },
  ];
  const pageCount = current ? pageCountOf(current.outcome) : 0;
  const page = Math.min(Math.max(session.scrollPosition.page, 1), Math.max(pageCount, 1));
  const PreviousIcon = ICONS['chevron-left'];
  const NextIcon = ICONS['chevron-right'];

  return (
    <div className="lf-preview-panel">
      <div className="lf-preview-panel__toolbar">
        {/* The target this pane is showing, by its declared name, and a
            pin so a later build of another target cannot replace it. Rendered only when the
            project actually has more than one thing to build — a one-target project has nothing
            to choose between, and a selector with one option is furniture. */}
        {targets.length > 1 ? (
          <div
            className="lf-preview-panel__group lf-preview-panel__target"
            role="group"
            aria-label={t('shell.statusBar.target.select')}
          >
            <Select
              variant="bare"
              label={t('shell.statusBar.target.select')}
              items={targets.map((target) => ({
                id: target.id,
                label: target.role ? `${target.name} (${target.role})` : target.name,
              }))}
              value={shownTargetId ?? ''}
              onChange={(key) => {
                const id = String(key);
                setActiveTarget(id);
                // Choosing from the pane's own selector moves the pin with it when one is set:
                // the user has just said which target they want to look at, and leaving the pin
                // on the previous one would make their own choice not take effect.
                if (pinnedTargetId !== null) {
                  setPinnedTarget(id);
                }
              }}
            />
            <ToggleButton
              isIconOnly
              isSelected={pinnedTargetId !== null}
              onChange={(selected) => { setPinnedTarget(selected ? shownTargetId : null); }}
            >
              {glyph('pin', t('preview.pin'))}
            </ToggleButton>
          </div>
        ) : null}
        <div className="lf-preview-panel__group">
          <SegmentedControl
            aria-label={t('preview.zoom.group')}
            options={fitModes.map((mode) => ({ id: mode.id, label: glyph(mode.icon, mode.label) }))}
            value={session.fitMode}
            onChange={(id) => {
              const mode = fitModes.find((candidate) => candidate.id === id);
              if (mode) {
                setFitMode(mode.id);
              }
            }}
          />
          {session.fitMode === 'free' && (
            <>
              <Button
                variant="ghost"
                size="sm"
                isIconOnly
                onPress={() => {
                  setZoomFactor(session.zoom - 0.1);
                }}
                aria-label={t('preview.zoom.out')}
              >
                −
              </Button>
              <span className="lf-preview-panel__zoom-label lf-numeric">
                {Math.round(session.zoom * 100)}%
              </span>
              <Button
                variant="ghost"
                size="sm"
                isIconOnly
                onPress={() => {
                  setZoomFactor(session.zoom + 0.1);
                }}
                aria-label={t('preview.zoom.in')}
              >
                +
              </Button>
            </>
          )}
        </div>
        <SegmentedControl
          aria-label={t('preview.layout.group')}
          options={layoutModes.map((mode) => ({ id: mode.id, label: glyph(mode.icon, mode.label) }))}
          value={session.layoutMode}
          onChange={(id) => {
            const mode = layoutModes.find((candidate) => candidate.id === id);
            if (mode) {
              setLayoutMode(mode.id);
            }
          }}
        />
        {session.layoutMode === 'single' && pageCount > 1 ? (
          <div className="lf-preview-panel__group" role="group" aria-label={t('preview.page.group')}>
            <Button
              variant="ghost"
              size="sm"
              isIconOnly
              aria-label={t('preview.page.previous')}
              isDisabled={page <= 1}
              onPress={() => { goToPage(page - 1, pageCount); }}
            >
              <PreviousIcon aria-hidden="true" />
            </Button>
            <span className="lf-preview-panel__page-label lf-numeric" aria-live="polite">
              {t('preview.page.indicator', { page, total: pageCount })}
            </span>
            <Button
              variant="ghost"
              size="sm"
              isIconOnly
              aria-label={t('preview.page.next')}
              isDisabled={page >= pageCount}
              onPress={() => { goToPage(page + 1, pageCount); }}
            >
              <NextIcon aria-hidden="true" />
            </Button>
          </div>
        ) : null}
        <div className="lf-preview-panel__group lf-preview-panel__end">
          <ToggleButton isIconOnly isSelected={session.syncEnabled} onChange={setSyncEnabled}>
            {glyph('include', t('preview.sync'))}
          </ToggleButton>
          {/* The Geometry Overlay's legend: offered only when there is a
              rendered page to draw over, and behind a button rather than in rows of its own,
              which took a narrow pane away from the score. */}
          {pageCount > 0 ? (
            <DialogTrigger>
              <Button variant="ghost" size="sm" isIconOnly aria-label={t('overlay.legend.title')}>
                {glyph('layers', t('overlay.legend.title'))}
              </Button>
              <Popover className="lf-preview-panel__popover" placement="bottom end">
                <AriaDialog aria-label={t('overlay.legend.title')}>
                  <OverlayLegend />
                </AriaDialog>
              </Popover>
            </DialogTrigger>
          ) : null}
        </div>
      </div>
      {current ? (
        <PreviewPages
          artifacts={current.outcome.artifacts}
          buildId={current.id}
          client={client}
          lsp={lsp}
          projectRoot={projectRoot}
          groupId={activeGroupId}
        />
      ) : (
        <div className="lf-preview-panel__empty">{noBuild}</div>
      )}
    </div>
  );
}
