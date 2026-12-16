// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { installThemeFromFile } from '../settings/installedThemes.js';

const THEME_COMMANDS: Command[] = [
  {
    id: 'themes.install',
    label: 'Theme: Install from File…',
    category: 'Settings',
    ideOnlyReason: 'A theme colours the workbench; a headless run has nothing to colour.',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (client) await installThemeFromFile(client);
    },
  },
];

export function useRegisterThemeCommands(): void {
  useEffect(() => {
    for (const command of THEME_COMMANDS) registerCommand(command);
    return () => { for (const command of THEME_COMMANDS) unregisterCommand(command.id); };
  }, []);
}

export { THEME_COMMANDS };
