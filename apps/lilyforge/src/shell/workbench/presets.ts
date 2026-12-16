// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Three user-invoked layout presets over
 * the existing panels — layout/focus only, never touching open files, dirty buffers, undo/redo,
 * build history, source cursor or grob selection.
 *
 * **Implementation choice, recorded per the permission to do this**: presets are applied
 * as a short sequence of live Dockview API calls (`focusWorkbenchPanel` to activate/reopen the
 * target tab, `group.api.setSize` to resize the shared bottom dock group) rather than by
 * constructing a synthetic `IDockviewSerializedLayout` and calling `fromJSON`. The workbench's
 * real default layout has exactly one dock group with more than one panel in it — the shared
 * bottom group (`bottomPanel`, `buildManager`, `grobInspector`, `collisions`, `spacing`,
 * `schemeConsole`, `explanation`, `metadataExplorer`, `search`, all tabbed together, confirmed by
 * `shell/workbench/layout.ts::DEFAULT_PANEL_LAYOUT`'s own `referencePanel` chain) — so "which
 * preset is active" only ever needs to decide *which tab in that one group is visible* and *how
 * tall that group is*. Hand-building Dockview's serialized grid/branch/leaf JSON to express that
 * would be strictly more code and strictly more fragile than the two API calls it takes to say the
 * same thing directly.
 */

import i18next from '../../i18n/index.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { getCurrentBridgeClient } from '../../bridge/currentClient.js';
import { log } from '../../log.js';
import { getActiveDockviewApi } from './dockviewApiRegistry.js';
import { focusWorkbenchPanel } from './actions.js';
import { applyDefaultPanelLayout } from './layout.js';
import type { WorkbenchPanelId } from './registry.js';

export type WorkbenchPresetId = 'authoring' | 'inspection' | 'debugging';

export interface WorkbenchPreset {
  id: WorkbenchPresetId;
  /** The panel that becomes the visible tab in the shared bottom dock group. */
  activePanel: WorkbenchPanelId;
  /** The shared bottom dock group's height while this preset is active — taller for the two
   * inspection-heavy presets, which need more room for tables/evidence than a build log does. */
  bottomGroupHeight: number;
}

const WORKBENCH_PRESETS: Readonly<Record<WorkbenchPresetId, WorkbenchPreset>> = {
  authoring: { id: 'authoring', activePanel: 'buildManager', bottomGroupHeight: 220 },
  inspection: { id: 'inspection', activePanel: 'grobInspector', bottomGroupHeight: 320 },
  debugging: { id: 'debugging', activePanel: 'collisions', bottomGroupHeight: 360 },
};

/** The layout as it stood immediately before the first preset applied in the current session —
 * `restoreUserWorkbenchLayout`'s undo target. Session-only, never persisted: the rule is
 * that applying a preset must not overwrite the user's saved custom layout, so there is nothing to
 * write here, only something to remember for as long as this window stays open. */
let prePresetSnapshot: unknown;

/** Exposed only so `presets.test.ts` can reset this module's session state between cases — a
 * fresh window has no other way to reach it, and production code never needs to clear it directly
 * (`restoreUserWorkbenchLayout`/`resetDefaultWorkbenchLayout` already do, as a side effect). */
export function clearWorkbenchPresetSession(): void {
  prePresetSnapshot = undefined;
}

export function applyWorkbenchPreset(id: WorkbenchPresetId): void {
  const api = getActiveDockviewApi();
  if (!api) {
    return;
  }

  if (prePresetSnapshot === undefined) {
    prePresetSnapshot = api.toJSON();
  }

  const preset = WORKBENCH_PRESETS[id];
  // Reopens the target panel first if the user had closed it — the same idempotent path
  // `NavRail`/the Command Palette use, so a preset never fails merely because its own panel is
  // not currently docked.
  focusWorkbenchPanel(preset.activePanel);
  api.getPanel('bottomPanel')?.group.api.setSize({ height: preset.bottomGroupHeight });

  const client = getCurrentBridgeClient();
  useLayoutStore.getState().setLastWorkbenchPreset(id, client);
}

/** Returns to whichever layout was current immediately before the first preset this session
 * applied; if no preset has been applied yet this session (e.g. after a reload), re-runs the same
 * restore-from-persisted-session path `PanelHost.tsx`'s own `onReady` uses. */
export function restoreUserWorkbenchLayout(): void {
  const api = getActiveDockviewApi();
  if (!api) {
    return;
  }

  if (prePresetSnapshot !== undefined) {
    try {
      api.fromJSON(prePresetSnapshot as Parameters<typeof api.fromJSON>[0]);
    } catch (error) {
      log.warn('workbench', 'could not restore the pre-preset layout', error);
    }
    prePresetSnapshot = undefined;
    useLayoutStore.getState().setLastWorkbenchPreset(undefined, getCurrentBridgeClient());
    return;
  }

  const persisted = useLayoutStore.getState().state.panels;
  if (persisted && typeof persisted === 'object') {
    try {
      api.fromJSON(persisted as Parameters<typeof api.fromJSON>[0]);
    } catch (error) {
      log.warn('workbench', 'could not restore the persisted layout', error);
    }
  }
  useLayoutStore.getState().setLastWorkbenchPreset(undefined, getCurrentBridgeClient());
}

/**
 * The explicit disaster-recovery action, callable while the app is already running (not only
 * automatically, the way `PanelHost.tsx`'s own `onReady` degrades a corrupt persisted layout) —
 * clears every panel and rebuilds the documented default from scratch, then persists that as the
 * new saved layout so a subsequent restart does not resurrect whatever was broken.
 */
export function resetDefaultWorkbenchLayout(): void {
  const api = getActiveDockviewApi();
  if (!api) {
    return;
  }
  api.clear();
  applyDefaultPanelLayout(api, i18next.t.bind(i18next));
  prePresetSnapshot = undefined;
  const client = getCurrentBridgeClient();
  useLayoutStore.getState().setPanels(api.toJSON(), client);
  useLayoutStore.getState().setLastWorkbenchPreset(undefined, client);
}

export { WORKBENCH_PRESETS };
