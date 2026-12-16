// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One "Focus: <panel>" command
 * per `WORKBENCH_PANELS` entry, registered the same way `registerProjectCommands.ts`/
 * `registerEditorCommands.ts` register theirs — so every panel `NavRail` can focus is also
 * reachable from the Command Palette ("every new launcher/preset/panel-focus action is
 * registered centrally and reachable from the Command Palette"), with no separate hand-written
 * command list to keep in sync (`registry.test.ts` checks the two never drift) — plus the design's
 * layout-preset/restore/reset commands `shell/status-bar/WorkbenchLayoutMenu.tsx` and the palette
 * both call, never reimplementing them.
 *
 * None of these has a headless `lilyforge` CLI equivalent by nature (there is no "workbench"
 * outside the IDE to focus a panel or rearrange a layout within) — every command here sets
 * `ideOnlyReason`, never a fabricated CLI mapping, per the Non-functional requirements.
 */

import { useEffect } from 'react';
import { registerCommand, unregisterCommand, type Command } from '../../commands/registry/index.js';
import i18next from '../../i18n/index.js';
import { focusWorkbenchPanel } from './actions.js';
import { applyWorkbenchPreset, restoreUserWorkbenchLayout, resetDefaultWorkbenchLayout } from './presets.js';
import { WORKBENCH_PANELS, workbenchPanelTitle } from './registry.js';

const FOCUS_PANEL_COMMANDS: Command[] = WORKBENCH_PANELS.map((panel) => ({
  id: panel.commandId,
  label: `Focus: ${workbenchPanelTitle(i18next.t.bind(i18next), panel.id)}`,
  category: 'View',
  ideOnlyReason: 'Focuses a workbench panel — there is no IDE-external "workbench" a headless CLI could focus one within.',
  run: () => {
    focusWorkbenchPanel(panel.id);
  },
}));

// Layout/focus-only presets, each an explicit user action reachable from the Command
// Palette and `StatusBar`'s `WorkbenchLayoutMenu` — never invoked automatically.
const PRESET_LABELS: Record<'authoring' | 'inspection' | 'debugging', string> = {
  authoring: 'Authoring Layout',
  inspection: 'Inspection Layout',
  debugging: 'Debugging Layout',
};

const PRESET_COMMANDS: Command[] = (Object.keys(PRESET_LABELS) as (keyof typeof PRESET_LABELS)[]).map((id) => ({
  id: `workbench.applyPreset.${id}`,
  label: `Layout: ${PRESET_LABELS[id]}`,
  category: 'View',
  ideOnlyReason: 'Rearranges IDE panel focus — there is no headless concept of a panel layout to apply.',
  run: () => {
    applyWorkbenchPreset(id);
  },
}));

const RESTORE_COMMAND: Command = {
  id: 'workbench.restoreUserLayout',
  label: 'Layout: Restore Previous',
  category: 'View',
  ideOnlyReason: 'Undoes a layout preset — there is no headless concept of a panel layout to restore.',
  run: () => {
    restoreUserWorkbenchLayout();
  },
};

const RESET_COMMAND: Command = {
  id: 'workbench.resetDefaultLayout',
  label: 'Layout: Reset to Default',
  category: 'View',
  ideOnlyReason: 'Rebuilds the default IDE panel arrangement — there is no headless concept of a panel layout to reset.',
  run: () => {
    resetDefaultWorkbenchLayout();
  },
};

const WORKBENCH_COMMANDS: Command[] = [
  ...FOCUS_PANEL_COMMANDS,
  ...PRESET_COMMANDS,
  RESTORE_COMMAND,
  RESET_COMMAND,
];

/** Registered once from `Shell.tsx`, alongside the app's other `useRegister*Commands()` calls. */
export function useRegisterWorkbenchCommands(): void {
  useEffect(() => {
    for (const command of WORKBENCH_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of WORKBENCH_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { WORKBENCH_COMMANDS };
