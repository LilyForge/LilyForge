// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The commands that reach the LilyPond Toolchain Manager and the build-target model.
 *
 * # `toolchain.manage` is the one stable command
 *
 * **One** stable command opens the manager, and every
 * route — Settings, the status-bar indicator, the Build Manager, the no-toolchain empty state,
 * first-run onboarding — opens the same model. That is enforced by there being exactly one command
 * and one store: a caller that wants to preselect something passes a focus to
 * `useToolchainManagerStore.open`, it does not build a dialog of its own.
 *
 * # Why these have CLI equivalents and the file commands do not
 *
 * Managing installations and choosing what to build are domain actions with real headless
 * counterparts — `lilyforge toolchain resolve`, `lilyforge target list`, `lilyforge build
 * --target`. Opening the *dialog* is not the action; the action is what the dialog does.
 */

import { useEffect } from 'react';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { log } from '../log.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { decomposeTargetId, useTargetStore } from '../stores/targetStore.js';
import { useToolchainManagerStore } from '../stores/toolchainManagerStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { withTrustConfirmation } from '../trust/withTrustConfirmation.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import i18next from '../i18n/index.js';

/** `id` → the `lilyforge` invocation this command mirrors, for the documentation cross-check. */
export const TOOLCHAIN_CLI_EQUIVALENTS: Record<string, string> = {
  'toolchain.manage': 'lilyforge toolchain list / add / use / resolve',
  'toolchain.rescan': 'lilyforge toolchain refresh',
  'toolchain.explain': 'lilyforge toolchain resolve',
  'target.select': 'lilyforge target list',
  'target.buildCurrent': 'lilyforge build --target <ID>',
  'target.buildAll': 'a shell loop over `lilyforge target list --json` calling `lilyforge build --target`',
  'artifacts.clean': 'lilyforge artifact clean [--yes]',
  'catalog.search': 'lilyforge catalog search <TEXT>',
};

const TOOLCHAIN_COMMANDS: Command[] = [
  {
    id: 'toolchain.manage',
    label: 'Toolchain: Manage LilyPond Installations…',
    category: 'Toolchain',
    run: () => {
      useToolchainManagerStore.getState().open();
    },
  },
  {
    id: 'toolchain.rescan',
    label: 'Toolchain: Rescan for LilyPond',
    category: 'Toolchain',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      await useToolchainManagerStore.getState().rescan(client);
    },
  },
  {
    id: 'toolchain.explain',
    label: 'Toolchain: Why This LilyPond?',
    category: 'Toolchain',
    run: () => {
      // The explanation lives inside the manager rather than in a dialog of its own: a user asking
      // "why this one?" almost always wants to change the answer next, and the controls that do
      // that are right there.
      useToolchainManagerStore.getState().open({
        target: useTargetStore.getState().activeTargetId ?? undefined,
      });
    },
  },
  {
    id: 'target.select',
    label: 'Build: Select Target',
    category: 'Build',
    isEnabled: () => useTargetStore.getState().targets.length > 0,
    run: () => {
      // Cycles to the next target rather than opening a picker: the Preview and Build Manager
      // toolbars both carry a real selector, and a palette command's job is to be the keyboard
      // route to the same state, not a second way to browse it.
      const store = useTargetStore.getState();
      if (store.targets.length === 0) {
        return;
      }
      const index = store.targets.findIndex((target) => target.id === store.activeTargetId);
      const next = store.targets[(index + 1) % store.targets.length];
      if (next) {
        store.setActiveTarget(next.id);
      }
    },
  },
  {
    id: 'target.buildCurrent',
    label: 'Build: Build Current Target',
    category: 'Build',
    defaultKeybinding: 'mod+shift+enter',
    isEnabled: () => useTargetStore.getState().activeTargetId !== null,
    run: async () => {
      const client = getCurrentBridgeClient();
      const target = useTargetStore.getState().activeTargetId;
      if (!client || !target) {
        return;
      }
      // The same trust dance and the same `build/run` the Build Manager's Start button uses — a
      // palette command is the keyboard route to an action, never a second implementation of it.
      await withTrustConfirmation(i18next.t('commandTitles.target-buildCurrent'), (trust) =>
        useBuildStore.getState().run(client, {
          entry: decomposeTargetId(target)?.entry,
          profile: decomposeTargetId(target)?.profile,
          target,
          trust,
        }),
      ).catch((error: unknown) => {
        log.error('toolchain-commands', 'could not build the current target', error);
      });
    },
  },
  {
    id: 'target.buildAll',
    label: 'Build: Build All Targets',
    category: 'Build',
    isEnabled: () => useTargetStore.getState().targets.length > 0,
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      await withTrustConfirmation(i18next.t('commandTitles.target-buildAll'), (trust) =>
        useBuildStore.getState().buildMany(client, { trust }),
      ).catch((error: unknown) => {
        log.error('toolchain-commands', 'could not build every target', error);
      });
    },
  },
  {
    id: 'artifacts.show',
    label: 'Artifacts: Show Manager',
    category: 'Build',
    ideOnlyReason:
      'Focuses a panel. `lilyforge artifact list` prints the same set headlessly; there is no '
      + 'panel to focus in a shell.',
    run: () => {
      focusWorkbenchPanel('artifacts');
    },
  },
  {
    id: 'artifacts.clean',
    label: 'Artifacts: Clean Output',
    category: 'Build',
    isEnabled: () => Boolean(getCurrentBridgeClient()),
    run: () => {
      // Opens the panel rather than deleting: `artifact/clean`'s contract is preview-then-confirm,
      // and a palette entry that deleted derived output on one keystroke would skip the half of
      // that contract the user is supposed to read.
      focusWorkbenchPanel('artifacts');
    },
  },
  {
    id: 'catalog.search',
    label: 'Catalog: Search Grobs and Properties',
    category: 'Inspection',
    defaultKeybinding: 'mod+shift+k',
    run: () => {
      focusWorkbenchPanel('catalog');
    },
  },
  {
    id: 'target.pinPreview',
    label: 'Preview: Pin to Current Target',
    category: 'Build',
    ideOnlyReason:
      'Pins the preview pane to one target so a later build of another does not replace what is '
      + 'on screen. There is no preview pane in a headless process to pin.',
    isEnabled: () => useTargetStore.getState().activeTargetId !== null,
    run: () => {
      const store = useTargetStore.getState();
      // A toggle: pinning what is already pinned is how a user unpins it, and a separate "unpin"
      // command would be one more thing to find.
      store.setPinnedTarget(store.pinnedTargetId === null ? store.activeTargetId : null);
    },
  },
];

/** Register the toolchain and target commands on mount — mounted once from `Shell.tsx`. */
export function useRegisterToolchainCommands(): void {
  useEffect(() => {
    for (const command of TOOLCHAIN_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of TOOLCHAIN_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

/**
 * Raise a notification that routes to the Toolchain Manager.
 *
 * The one place a toolchain failure becomes a notification, so every such failure offers the same
 * action rather than each call site remembering to attach one. Before notifications could carry an
 * action at all, a build that failed for want of a LilyPond said so and stopped there.
 */
export function notifyToolchainProblem(title: string, message?: string, detail?: string): void {
  log.warn('toolchain', title, message);
  useNotificationsStore.getState().push({
    level: 'error',
    title,
    message,
    detail,
    actions: [{ commandId: 'toolchain.manage' }],
  });
}

export { TOOLCHAIN_COMMANDS };
