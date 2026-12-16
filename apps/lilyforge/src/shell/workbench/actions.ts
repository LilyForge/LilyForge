// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The design system's discovery/focus layer: the concrete
 * gap the audit found is that a user who closes a Dockview tab has no way back except the
 * Command Palette re-running a command that does not exist yet. `focusWorkbenchPanel` is that
 * command's implementation — idempotent (AC-4: repeated invocation activates the existing panel,
 * never creates a duplicate) and self-healing (reopens a closed panel using the same placement
 * `shell/panels/PanelHost.tsx`'s own `defaultLayout()` uses, so a reopened panel docks exactly
 * where it would have on a fresh session).
 */

import i18next from '../../i18n/index.js';
import { getActiveDockviewApi } from './dockviewApiRegistry.js';
import { DEFAULT_PANEL_LAYOUT_BY_ID } from './layout.js';
import { workbenchPanelTitle, type WorkbenchPanelId } from './registry.js';

export function focusWorkbenchPanel(id: WorkbenchPanelId): void {
  const api = getActiveDockviewApi();
  if (!api) {
    return;
  }

  const existing = api.getPanel(id);
  if (existing) {
    existing.api.setActive();
    return;
  }

  const placement = DEFAULT_PANEL_LAYOUT_BY_ID[id];
  api.addPanel({
    id,
    component: id,
    title: workbenchPanelTitle(i18next.t.bind(i18next), id),
    position: placement.position,
  });
}
