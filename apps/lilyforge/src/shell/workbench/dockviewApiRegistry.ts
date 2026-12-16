// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A plain (non-hook) mirror of the currently-mounted `DockviewApi`, for the same reason
 * `bridge/currentClient.ts` exists: a `Command.run()` (`commands/registry/index.ts`) has no hook
 * context, but `shell/workbench/actions.ts::focusWorkbenchPanel` and
 * `shell/workbench/presets.ts::applyWorkbenchPreset` still need "whichever Dockview instance is
 * live right now" to focus or rearrange panels. Kept to this one purpose — every component-tree
 * consumer keeps reading the API through `DockviewReact`'s own `onReady`/ref, never this module.
 */

import type { DockviewApi } from 'dockview-react';

let current: DockviewApi | undefined;

export function getActiveDockviewApi(): DockviewApi | undefined {
  return current;
}

export function setActiveDockviewApi(api: DockviewApi | undefined): void {
  current = api;
}
