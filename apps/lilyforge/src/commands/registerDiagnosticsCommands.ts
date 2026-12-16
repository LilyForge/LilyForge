// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Copy System Information and Export Diagnostic Report: the two support actions. Both run only
 * when asked, and neither sends anything anywhere.
 */

import { useEffect } from 'react';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { useDiagnosticsUiStore } from '../diagnostics/diagnosticsStore.js';
import { gatherDiagnostics, systemSummary } from '../diagnostics/report.js';
import { log } from '../log.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';

/** `id` → the `lilyforge` invocation this command mirrors. */
export const DIAGNOSTICS_CLI_EQUIVALENTS: Record<string, string> = {
  'help.copySystemInfo': 'lilyforge --version',
};

export const DIAGNOSTICS_COMMANDS: Command[] = [
  {
    id: 'help.copySystemInfo',
    label: 'Help: Copy System Information',
    category: 'Help',
    run: async () => {
      const summary = systemSummary(await gatherDiagnostics(getCurrentBridgeClient()));
      await navigator.clipboard.writeText(summary).catch((error: unknown) => {
        log.warn('diagnostics', 'could not copy the system information', error);
      });
    },
  },
  {
    id: 'help.exportDiagnostics',
    label: 'Help: Export Diagnostic Report…',
    category: 'Help',
    ideOnlyReason:
      "The report describes the running application's own state: its failures, warnings and recovery.",
    run: () => {
      useDiagnosticsUiStore.getState().show();
    },
  },
];

export function useRegisterDiagnosticsCommands(): void {
  useEffect(() => {
    for (const command of DIAGNOSTICS_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of DIAGNOSTICS_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}
