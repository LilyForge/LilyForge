// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Dockview-typed half of the workbench's one panel table — `registry.ts`'s sibling. Where
 * `registry.ts` says *what a panel is called and which group it belongs to*, this says *where
 * Dockview places it by default*: the exact `AddPanelOptions['position']` chain
 * `shell/panels/PanelHost.tsx`'s `defaultLayout()` used to build imperatively, one `api.addPanel`
 * call at a time. Kept Dockview-typed and separate from `registry.ts` so a plain action module
 * (`shell/workbench/actions.ts`, `presets.ts`) that only needs "where does panel X normally dock"
 * does not have to import the whole panel-host React module to reopen one closed panel.
 *
 * Two tables, not one, and the split is a design decision rather than bookkeeping:
 *
 * - {@link DEFAULT_PANEL_LAYOUT} is what a *fresh session opens*. It is deliberately short. Every
 *   panel this application has used to be opened at startup and tabbed into a single bottom dock
 *   group — nine tabs across the bottom of the window, presenting nine unrelated tools as equals
 *   before the user has opened a file. That is not a layout, it is an inventory, and it made the
 *   three layout presets pointless: everything was already open, so a preset could only ever
 *   change which tab was in front.
 * - {@link DEFERRED_PANEL_PLACEMENTS} is where the rest dock *when something opens them* — the nav
 *   rail, the Command Palette, a layout preset. They all reference `bottomPanel`, which the
 *   startup table always creates, so any one of them can be reopened on its own without depending
 *   on which of its siblings happen to be open (a chain like `spacing` → `collisions` →
 *   `grobInspector` would fail to reopen `spacing` the moment `collisions` was closed).
 *
 * Nothing is unreachable: `WORKBENCH_PANELS` still lists every panel, the rail still shows every
 * panel grouped, and `focusWorkbenchPanel` opens any of them from either table.
 *
 * Order matters within the startup table: each entry after the first references an *earlier*
 * entry's own `id` as its `referencePanel`.
 */

import type { AddPanelPositionOptions, DockviewApi } from 'dockview-react';
import { WORKBENCH_PANELS, workbenchPanelTitle, type WorkbenchPanelId } from './registry.js';

export interface PanelPlacement {
  id: WorkbenchPanelId;
  /** Omitted only for `editorArea` — the first panel added, which needs no position of its own. */
  position?: AddPanelPositionOptions;
}

export const DEFAULT_PANEL_LAYOUT: readonly PanelPlacement[] = [
  { id: 'editorArea' },
  { id: 'sidebar', position: { direction: 'left', referencePanel: 'editorArea' } },
  { id: 'bottomPanel', position: { direction: 'below', referencePanel: 'editorArea' } },
  { id: 'problems', position: { referencePanel: 'bottomPanel' } },
  { id: 'buildManager', position: { referencePanel: 'bottomPanel' } },
  { id: 'previewArea', position: { direction: 'right', referencePanel: 'editorArea' } },
];

/** The panels a fresh session does *not* open, and where each docks the moment something does —
 * all into the bottom group `DEFAULT_PANEL_LAYOUT` always creates. See this module's header for
 * why these are held back rather than opened at startup. */
export const DEFERRED_PANEL_PLACEMENTS: readonly PanelPlacement[] = [
  { id: 'grobInspector', position: { referencePanel: 'bottomPanel' } },
  { id: 'collisions', position: { referencePanel: 'bottomPanel' } },
  { id: 'spacing', position: { referencePanel: 'bottomPanel' } },
  { id: 'schemeConsole', position: { referencePanel: 'bottomPanel' } },
  { id: 'explanation', position: { referencePanel: 'bottomPanel' } },
  { id: 'metadataExplorer', position: { referencePanel: 'bottomPanel' } },
  { id: 'search', position: { referencePanel: 'bottomPanel' } },
  // Tabbed with the Project Explorer rather than dropped into the bottom group: the outline and
  // the include tree are read beside a file, and the sidebar is where "where am I in this
  // project" already lives.
  { id: 'structure', position: { referencePanel: 'sidebar' } },
  { id: 'artifacts', position: { referencePanel: 'bottomPanel' } },
  { id: 'catalog', position: { referencePanel: 'bottomPanel' } },
  { id: 'documentation', position: { referencePanel: 'bottomPanel' } },
  { id: 'playback', position: { referencePanel: 'bottomPanel' } },
];

/** Every panel's placement, whether it opens at startup or on demand — the lookup
 * `focusWorkbenchPanel` uses, which must cover all of `WORKBENCH_PANELS` or a panel would be
 * impossible to reopen once closed. */
export const DEFAULT_PANEL_LAYOUT_BY_ID: Readonly<Record<WorkbenchPanelId, PanelPlacement>> =
  Object.fromEntries(
    [...DEFAULT_PANEL_LAYOUT, ...DEFERRED_PANEL_PLACEMENTS].map((placement) => [placement.id, placement]),
  ) as Record<WorkbenchPanelId, PanelPlacement>;

/** Sizing applied once, after every panel exists — `shell/panels/PanelHost.tsx`'s own
 * `defaultLayout()` `setSize` calls, unaffected by panel-registration order. */
export const DEFAULT_PANEL_SIZES: Readonly<Partial<Record<WorkbenchPanelId, { width?: number; height?: number }>>> = {
  sidebar: { width: 260 },
  bottomPanel: { height: 220 },
  previewArea: { width: 420 },
};

/** The editor area's own floor: the sidebar and preview panels
 * claim a fixed pixel width each and everything left over goes to the editor — on a narrower
 * window, or when a *previous* session's narrower proportions are restored verbatim, that
 * leftover can shrink to a sliver. A hard minimum, reapplied on every path that can produce a
 * layout (fresh creation, session restore, the design system's live reset), is what keeps the editor usable
 * regardless of how the rest of the layout settled. */
export const EDITOR_AREA_MINIMUM_WIDTH = 420;

export function applyEditorAreaConstraints(api: DockviewApi): void {
  api.getPanel('editorArea')?.group.api.setConstraints({ minimumWidth: EDITOR_AREA_MINIMUM_WIDTH });
}

/** A `t` function narrow enough to call with a bare key — matches `build/statusPresentation.ts`'s
 * own `Translate` type, the established pattern for this kind of presentation helper. */
type Translate = (key: string) => string;

/**
 * The one place the default workbench layout is actually built on a live
 * `DockviewApi` — `shell/panels/PanelHost.tsx`'s fresh-session path and
 * `shell/workbench/presets.ts`'s explicit "Reset default workbench" action both call this rather
 * than each re-running their own `addPanel` sequence. Assumes `api` has no panels yet (a fresh
 * `DockviewReact` mount, or right after `api.clear()`) — reapplying it on top of an already-
 * populated api would try to add panels whose ids already exist.
 */
export function applyDefaultPanelLayout(api: DockviewApi, t: Translate): void {
  for (const placement of DEFAULT_PANEL_LAYOUT) {
    api.addPanel({
      id: placement.id,
      component: placement.id,
      title: workbenchPanelTitle(t, placement.id),
      position: placement.position,
    });
  }
  for (const [id, size] of Object.entries(DEFAULT_PANEL_SIZES)) {
    api.getPanel(id)?.group.api.setSize(size);
  }
  applyEditorAreaConstraints(api);
}

/**
 * Dockview stores a panel's title as a plain string — set once by `addPanel`, and persisted
 * verbatim in `api.toJSON()`. Nothing about it follows the active locale: a layout restored from
 * a session saved in Italian, or a live switch to English, would otherwise keep every open tab in
 * the language it was created in. Called on every restore and on every language change, so each
 * open panel's title is always re-read from the current locale rather than trusted from storage.
 */
export function applyPanelTitles(api: DockviewApi, t: Translate): void {
  for (const descriptor of WORKBENCH_PANELS) {
    api.getPanel(descriptor.id)?.api.setTitle(workbenchPanelTitle(t, descriptor.id));
  }
}
