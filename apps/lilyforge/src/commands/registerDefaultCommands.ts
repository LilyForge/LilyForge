// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The application-level commands mounted once from `Shell.tsx`. Every one of these has a documented CLI equivalent, verified by the table in
 * `docs/book/src/developer-guide/lilyforge.md`'s command-registry section and exercised by
 * `registerDefaultCommands.test.ts`'s own cross-check — the non-functional requirement that
 * "every command exposed here must have a CLI equivalent" is what keeps this list from growing to
 * include IDE-only actions (theme switching, panel visibility) that have no `lilyforge` subcommand
 * at all.
 *
 * Each `run()` reads `bridge/currentClient.ts` rather than receiving a client as an argument: a
 * `Command` has no hook context to call `useBridgeClient()` from, and this is the one designed
 * escape hatch for that (see that module's own doc).
 */

import { useEffect } from 'react';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { useBuildStore } from '../stores/buildStore.js';
import { decomposeTargetId, useTargetStore } from '../stores/targetStore.js';
import { useToolchainStore } from '../stores/toolchainStore.js';
import { useSettingsUiStore } from '../stores/settingsUiStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { withTrustConfirmation } from '../trust/withTrustConfirmation.js';
import i18next from '../i18n/index.js';

/** `id` → the `lilyforge` CLI invocation this command mirrors, for the documentation
 * cross-check (`registerDefaultCommands.test.ts`). */
export const CLI_EQUIVALENTS: Record<string, string> = {
  'build.start': 'lilyforge build',
  'build.check': 'lilyforge check',
  'build.cancel': 'Ctrl+C during `lilyforge build`/`lilyforge build --watch`',
  'build.toggleWatch': 'lilyforge build --watch',
  'toolchain.refresh': 'lilyforge toolchain refresh',
  'settings.open': 'lilyforge config show / lilyforge config schema',
};

function notifyIfFailed(title: string): void {
  const error = useBuildStore.getState().error;
  if (error) {
    useNotificationsStore.getState().push({
      level: 'error',
      title,
      message: error.message,
      detail: `${error.code}: ${error.message}`,
    });
  }
}

/** The target the status bar names, as the parameters `build/run` takes. Empty when no target is
 * active, in which case the backend falls back to the project's default entry point — so a project
 * with several scores builds the one the user selected, not merely the first. */
function activeTargetParams(): { entry?: string; profile?: string; target?: string } {
  const target = useTargetStore.getState().activeTargetId;
  const decomposed = target === null ? undefined : decomposeTargetId(target);
  if (target === null || !decomposed) {
    return {};
  }
  return { entry: decomposed.entry, profile: decomposed.profile, target };
}

const DEFAULT_COMMANDS: Command[] = [
  {
    id: 'build.start',
    label: 'Build: Start',
    category: 'Build',
    defaultKeybinding: 'mod+shift+b',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      try {
        await withTrustConfirmation(i18next.t('commandTitles.build-start'), (trust) =>
          useBuildStore.getState().run(client, { ...activeTargetParams(), trust }),
        );
      } catch {
        notifyIfFailed(i18next.t('notices.buildStartFailed'));
      }
    },
  },
  {
    id: 'build.check',
    label: 'Build: Check (no artifacts)',
    category: 'Build',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      try {
        await withTrustConfirmation(i18next.t('commandTitles.build-check'), (trust) =>
          useBuildStore.getState().run(client, { ...activeTargetParams(), profile: 'check', trust }),
        );
      } catch {
        notifyIfFailed(i18next.t('notices.buildCheckFailed'));
      }
    },
  },
  {
    id: 'build.cancel',
    label: 'Build: Cancel',
    category: 'Build',
    isEnabled: () => useBuildStore.getState().queue.length > 0,
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      await useBuildStore.getState().cancelAll(client);
    },
  },
  {
    id: 'build.toggleWatch',
    label: 'Build: Toggle Auto-Build on Save',
    category: 'Build',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      await useBuildStore.getState().setAutoBuild(client, !useBuildStore.getState().autoBuild);
    },
  },
  {
    id: 'toolchain.refresh',
    label: 'Toolchain: Refresh',
    category: 'Build',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      await useToolchainStore.getState().load(client);
      await useBuildStore.getState().loadToolchains(client);
      await client.request('build/toolchain-refresh', undefined).catch(() => {
        // Best-effort: the two loads above already reflect the previously cached state either way.
      });
    },
  },
  {
    id: 'settings.open',
    label: 'Settings: Open',
    category: 'Settings',
    defaultKeybinding: 'mod+,',
    run: () => {
      useSettingsUiStore.getState().open();
    },
  },
];

/** Register every default command on mount, unregister on unmount — mounted once from
 * `Shell.tsx`. */
export function useRegisterDefaultCommands(): void {
  useEffect(() => {
    for (const command of DEFAULT_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of DEFAULT_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { DEFAULT_COMMANDS };
