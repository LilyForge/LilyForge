// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Save, Save All, Save As and Revert as **registered commands**.
 *
 * # Why this file exists at all
 *
 * Previously the only save trigger in the entire application was
 * `instance.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, …)`, registered on the Monaco
 * instance itself. Three consequences, every one of them a real defect in the most-used action in
 * the product: it fired **only while focus was inside an editor**, so pressing ⌘S with the Project
 * Explorer focused did nothing; it appeared in neither the Command Palette nor the native File
 * menu; and it could not be rebound from Keybindings settings, because the keybinding registry had
 * never heard of it.
 *
 * Registering `editor.save` here fixes all three at once, and the Monaco keybinding stays — it is
 * now a *shortcut to a command* rather than the command's only existence, which is what makes ⌘S
 * inside the editor and ⌘S anywhere else the same action.
 *
 * # Why these are `ideOnlyReason` rather than `CLI_EQUIVALENTS`
 *
 * "Save the buffer I have open" presupposes a buffer, which a one-shot CLI process does not have.
 * The *file writing* underneath is `project/save-file`, which the CLI reaches by simply writing the
 * file. `registerDefaultCommands.ts`'s cross-check is about actions whose premise is a headless
 * analogue could exist; these four's premise is an open editor.
 */

import { useEffect } from 'react';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { pickSavePath } from '../bridge/dialog.js';
import { openFile, reloadFile, saveFile } from '../editor/sync/fileSync.js';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { log } from '../log.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import i18next from '../i18n/index.js';

/** The path of the tab the user is looking at, or `undefined` when no file is open. */
function activePath(): string | undefined {
  const tabs = useTabsStore.getState();
  return tabs.groups.find((group) => group.id === tabs.activeGroupId)?.activeTab ?? undefined;
}

/** Every open path that has unsaved changes, in tab order. */
function dirtyPaths(): string[] {
  const tabs = useTabsStore.getState();
  return Object.keys(tabs.documents).filter((path) => tabs.isDirty(path));
}

function report(title: string, error: unknown): void {
  log.error('file-commands', title, error);
  useNotificationsStore.getState().push({
    level: 'error',
    title,
    message: error instanceof Error ? error.message : String(error),
  });
}

const FILE_COMMANDS: Command[] = [
  {
    id: 'editor.save',
    label: 'File: Save',
    category: 'File',
    defaultKeybinding: 'mod+s',
    ideOnlyReason:
      'Writes the buffer currently open in the editor. A one-shot CLI process has no open '
      + 'buffer to write; the file itself is written by `project/save-file`, which a script '
      + 'reaches by simply writing the file.',
    isEnabled: () => activePath() !== undefined,
    run: async () => {
      const client = getCurrentBridgeClient();
      const path = activePath();
      if (!client || !path) {
        return;
      }
      // Saving a clean buffer is a no-op rather than a refusal: ⌘S on an unchanged file is a
      // reflex, and answering it with an error would be wrong about what the user did.
      if (!useTabsStore.getState().isDirty(path)) {
        return;
      }
      await saveFile(path, client).catch((error: unknown) => {
        report(i18next.t('notices.saveFailed'), error);
      });
    },
  },
  {
    id: 'editor.saveAll',
    label: 'File: Save All',
    category: 'File',
    defaultKeybinding: 'mod+alt+s',
    ideOnlyReason: 'Writes every open buffer. See `editor.save`.',
    isEnabled: () => dirtyPaths().length > 0,
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      // Sequential, not `Promise.all`: each save is an independent bridge write, and reporting
      // "three of five saved, here is what failed" needs the failures attributable to their files.
      const failures: string[] = [];
      for (const path of dirtyPaths()) {
        await saveFile(path, client).catch((error: unknown) => {
          log.error('file-commands', `could not save ${path}`, error);
          failures.push(path);
        });
      }
      if (failures.length > 0) {
        useNotificationsStore.getState().push({
          level: 'error',
          title: i18next.t('notices.saveAllFailed'),
          message: failures.join(', '),
        });
      }
    },
  },
  {
    id: 'editor.saveAs',
    label: 'File: Save As…',
    category: 'File',
    defaultKeybinding: 'mod+shift+s',
    ideOnlyReason:
      'Opens the native OS save dialog to choose a destination. The CLI takes a path as an '
      + 'argument and has no dialog to open.',
    isEnabled: () => activePath() !== undefined,
    run: async () => {
      const client = getCurrentBridgeClient();
      const lsp = getCurrentLspClient();
      const root = useProjectStore.getState().project?.root;
      const path = activePath();
      if (!client || !lsp || !root || !path) {
        return;
      }
      try {
        const destination = await pickSavePath(path);
        if (!destination) {
          // Cancellation is a successful no-op, never an error — the same contract every other
          // native dialog in this application already keeps.
          return;
        }
        const document = useTabsStore.getState().documents[path];
        if (!document) {
          return;
        }
        const version = document.model.getVersionId();
        await client.request('project/save-file', {
          path: destination,
          content: document.model.getValue(),
          'line-ending': document.lineEnding,
          'has-bom': document.hasBom,
          'project-root': root,
        });
        // Retarget the open tab at the new file: the buffer the
        // user is looking at is now that file, and leaving them editing the old one after a
        // "Save As" is the behaviour every editor gets wrong once and never again.
        const tabs = useTabsStore.getState();
        await openFile(root, destination, tabs.activeGroupId, client, lsp);
        if (useProjectStore.getState().project?.root === root &&
            tabs.documents[path]?.model === document.model && document.model.getVersionId() === version &&
            useTabsStore.getState().documents[destination]) tabs.closeTab(tabs.activeGroupId, path);
      } catch (error: unknown) {
        report(i18next.t('notices.saveCopyFailed'), error);
      }
    },
  },
  {
    id: 'editor.revert',
    label: 'File: Revert',
    category: 'File',
    ideOnlyReason:
      'Discards the open buffer and rereads the file. A process with no buffer has nothing to '
      + 'discard.',
    isEnabled: () => {
      const path = activePath();
      return path !== undefined && useTabsStore.getState().isDirty(path);
    },
    run: async () => {
      const client = getCurrentBridgeClient();
      const path = activePath();
      if (!client || !path) {
        return;
      }
      // `reloadFile` is the same routine an external change already uses when the buffer is clean,
      // including its `pushEditOperations` (rather than `setValue`) rewrite — so a revert the user
      // regrets is recoverable with one undo, and the conflict model is one model rather than two.
      await reloadFile(path, client).catch((error: unknown) => {
        report(i18next.t('notices.revertFailed'), error);
      });
    },
  },
];

/** Register the file commands on mount, unregister on unmount — mounted once from `Shell.tsx`. */
export function useRegisterFileCommands(): void {
  useEffect(() => {
    for (const command of FILE_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of FILE_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { FILE_COMMANDS };
