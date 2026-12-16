// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Forwards a native menu click (`src-tauri/src/main.rs::build_menu`'s File menu) into the same
 * command registry the Command Palette already runs commands through — the Rust side only knows
 * *which item id* was clicked, never what running it actually does; this is the one place that id
 * becomes a real action. Every id `build_menu` emits is chosen to equal an existing
 * `registerProjectCommands.ts` command id for exactly this reason.
 */

import { useEffect } from 'react';
import { listenForMenuCommands } from '../bridge/nativeMenu.js';
import { getCommand } from './registry/index.js';
import { log } from '../log.js';

export function useNativeMenuBridge(): void {
  useEffect(() => {
    return listenForMenuCommands((commandId) => {
      const command = getCommand(commandId);
      if (!command) {
        log.warn('native-menu', `no command registered for menu item "${commandId}"`);
        return;
      }
      Promise.resolve(command.run()).catch((error: unknown) => {
        log.error('native-menu', `menu item "${commandId}" failed`, error);
      });
    });
  }, []);
}
