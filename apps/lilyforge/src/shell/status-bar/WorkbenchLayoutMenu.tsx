// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one visible control for the
 * Authoring/Inspection/Debugging layout presets plus Restore/Reset — a status-bar menu, not a
 * `NavRail` footer item (the rail is a fixed 2.5rem icon strip with no room for the trigger's own
 * label; the status bar already hosts every other "current mode" control — theme, locale). Every
 * item here calls an existing registered command (`registerWorkbenchCommands.ts`) rather than
 * calling `shell/workbench/presets.ts` directly, so the Command Palette and this menu can never
 * behave differently for the same action.
 */

import { useTranslation } from 'react-i18next';
import { Menu, type MenuAction } from '../../design-system/primitives/index.js';
import { getCommand } from '../../commands/registry/index.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import type { WorkbenchPresetId } from '../workbench/presets.js';

const PRESET_LABEL_KEYS: Record<WorkbenchPresetId, string> = {
  authoring: 'shell.statusBar.workbenchLayout.authoring',
  inspection: 'shell.statusBar.workbenchLayout.inspection',
  debugging: 'shell.statusBar.workbenchLayout.debugging',
};

function runCommand(id: string): void {
  void getCommand(id)?.run();
}

export function WorkbenchLayoutMenu(): React.JSX.Element {
  const { t } = useTranslation();
  const activePresetId = useLayoutStore((store) => store.state.lastWorkbenchPresetId);

  const triggerLabel = activePresetId && activePresetId in PRESET_LABEL_KEYS
    ? t(PRESET_LABEL_KEYS[activePresetId as WorkbenchPresetId])
    : t('shell.statusBar.workbenchLayout.label');

  const items: MenuAction[] = [
    {
      id: 'workbench.applyPreset.authoring',
      label: t('shell.statusBar.workbenchLayout.authoring'),
      onAction: () => { runCommand('workbench.applyPreset.authoring'); },
    },
    {
      id: 'workbench.applyPreset.inspection',
      label: t('shell.statusBar.workbenchLayout.inspection'),
      onAction: () => { runCommand('workbench.applyPreset.inspection'); },
    },
    {
      id: 'workbench.applyPreset.debugging',
      label: t('shell.statusBar.workbenchLayout.debugging'),
      onAction: () => { runCommand('workbench.applyPreset.debugging'); },
    },
    {
      id: 'workbench.restoreUserLayout',
      label: t('shell.statusBar.workbenchLayout.restore'),
      isSeparatorBefore: true,
      onAction: () => { runCommand('workbench.restoreUserLayout'); },
    },
    {
      id: 'workbench.resetDefaultLayout',
      label: t('shell.statusBar.workbenchLayout.reset'),
      onAction: () => { runCommand('workbench.resetDefaultLayout'); },
    },
  ];

  return <Menu label={triggerLabel} items={items} />;
}
