// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The project-opening lifecycle's Command Palette entries: `Project: Open Folder`, `Project: Open File`, `Project: Open Recent`,
 * `Project: Close`. A separate registration from `registerDefaultCommands.ts` on purpose — every
 * one of these is a native desktop interaction (a file/folder dialog, an in-app dialog listing
 * recent projects) with no headless `lilyforge` CLI equivalent by nature, so they use
 * `Command.ideOnlyReason` (`commands/registry/index.ts`) rather than `CLI_EQUIVALENTS`; keeping
 * them in their own file with their own cross-check (`registerProjectCommands.test.ts`) keeps
 * `registerDefaultCommands.test.ts`'s "every entry names a real `lilyforge` invocation" assertion
 * meaningful for the commands that assertion actually applies to.
 */

import { useEffect } from 'react';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { pickProjectFile, pickProjectFolder } from '../bridge/dialog.js';
import { requestOpenProject, requestCloseProject } from '../project/projectLifecycle.js';
import { openRecentUi } from '../project/openRecentUi.js';
import { useNewProjectWizardStore } from '../new-project-wizard/newProjectWizardStore.js';
import { useExplorerUiStore } from '../stores/explorerUiStore.js';
import { useManifestStore } from '../stores/manifestStore.js';
import { useOnboardingStore } from '../stores/onboardingStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { log } from '../log.js';

/** The path of the tab the user is looking at, for the file-scoped Explorer commands. */
function activeFilePath(): string | undefined {
  const tabs = useTabsStore.getState();
  return tabs.groups.find((group) => group.id === tabs.activeGroupId)?.activeTab ?? undefined;
}

const PROJECT_COMMANDS: Command[] = [
  {
    id: 'project.openFolder',
    label: 'Project: Open Folder',
    category: 'Project',
    // Also a native menu accelerator, which WebView2 never delivers while the webview has focus.
    defaultKeybinding: 'mod+o',
    ideOnlyReason:
      'Opens the native OS folder picker — the CLI already takes a path as a plain argument and has no dialog to open.',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      try {
        const path = await pickProjectFolder();
        if (path) {
          requestOpenProject(client, path);
        }
      } catch (error: unknown) {
        log.error('project-commands', 'could not open the folder picker', error);
      }
    },
  },
  {
    id: 'project.openFile',
    label: 'Project: Open File',
    category: 'Project',
    defaultKeybinding: 'mod+shift+o',
    ideOnlyReason: 'Opens the native OS file picker — the CLI has no dialog to open.',
    run: async () => {
      const client = getCurrentBridgeClient();
      if (!client) {
        return;
      }
      try {
        const path = await pickProjectFile();
        if (path) {
          requestOpenProject(client, path);
        }
      } catch (error: unknown) {
        log.error('project-commands', 'could not open the file picker', error);
      }
    },
  },
  {
    id: 'project.openRecent',
    label: 'Project: Open Recent',
    category: 'Project',
    ideOnlyReason:
      'Opens an in-app dialog listing recently opened projects — a GUI browsing affordance, not a headless action.',
    run: () => {
      openRecentUi.open();
    },
  },
  {
    id: 'project.newFromTemplate',
    label: 'Project: New From Template…',
    category: 'Project',
    defaultKeybinding: 'mod+shift+n',
    isEnabled: () => Boolean(getCurrentBridgeClient()),
    ideOnlyReason:
      'Opens an in-app wizard driving the same `lilyproject` templates `lilyforge project new '
      + '<PATH> --template <ID> [--title][--composer][--instrument]` already instantiates '
      + 'headlessly — this command is the GUI entry '
      + 'point, not a second implementation.',
    run: () => {
      const client = getCurrentBridgeClient();
      if (client) {
        void useNewProjectWizardStore.getState().open(client);
      }
    },
  },
  {
    id: 'project.newFromInstrumentation',
    label: 'Project: New From Instrumentation…',
    category: 'Project',
    isEnabled: () => Boolean(getCurrentBridgeClient()),
    ideOnlyReason:
      'Opens the same wizard on its Custom instrumentation steps, driving the `lilyproject` generator '
      + '`lilyforge project generate <PATH> (--spec <FILE> | --preset <ID>)` runs headlessly'
      + ' — the GUI entry point, not a second '
      + 'implementation.',
    run: () => {
      const client = getCurrentBridgeClient();
      if (client) {
        const wizard = useNewProjectWizardStore.getState();
        void wizard.open(client);
        wizard.setMode('custom');
        wizard.setStarted(true);
      }
    },
  },
  {
    id: 'explorer.moveFile',
    label: 'File: Move…',
    category: 'Project',
    ideOnlyReason:
      'Opens the Project Explorer\'s move dialog for the file you have open. The move itself is '
      + '`project/move-file`, which `lilyforge project move` reaches headlessly by naming both '
      + 'paths as arguments; a dialog has no headless analogue.',
    isEnabled: () => activeFilePath() !== undefined,
    run: () => {
      const path = activeFilePath();
      if (path) {
        // The explicit command its acceptance asks for, beside the
        // drag-and-drop. Both open the same dialog and run the same coordinated move.
        useExplorerUiStore.getState().requestMove(path);
        focusWorkbenchPanel('sidebar');
      }
    },
  },
  {
    id: 'explorer.revealActiveFile',
    label: 'File: Reveal in Project Explorer',
    category: 'Project',
    ideOnlyReason:
      'Selects a row in a panel. A headless process has no tree to select in.',
    isEnabled: () => activeFilePath() !== undefined,
    run: () => {
      const path = activeFilePath();
      if (path) {
        useExplorerUiStore.getState().requestReveal(path);
        focusWorkbenchPanel('sidebar');
      }
    },
  },
  {
    id: 'project.editManifest',
    label: 'Project: Edit lilyforge.toml…',
    category: 'Project',
    ideOnlyReason:
      'Opens a structured form over the manifest. The file itself is plain TOML a script edits '
      + 'directly, and `lilyforge project init` creates one; what the form adds is the origin, '
      + 'validation and compatibility display, which has no headless analogue.',
    isEnabled: () => Boolean(getCurrentBridgeClient()),
    run: () => {
      const client = getCurrentBridgeClient();
      if (client) {
        void useManifestStore.getState().open(client);
      }
    },
  },
  {
    id: 'help.onboarding',
    label: 'Help: Getting Started',
    category: 'Help',
    ideOnlyReason:
      'Walks through opening this window for the first time — a LilyPond, a project, a target, a '
      + 'profile and a build. Every step is an ordinary command with its own CLI equivalent; the '
      + 'sequence is the part that only exists in a window.',
    run: () => {
      useOnboardingStore.getState().open();
    },
  },
  {
    id: 'project.close',
    label: 'Project: Close',
    category: 'Project',
    isEnabled: () => Boolean(getCurrentBridgeClient()),
    ideOnlyReason:
      "The CLI is a one-shot process with no persistent \"currently open project\" to close — this only exists because the IDE holds one across commands.",
    run: () => {
      const client = getCurrentBridgeClient();
      if (client) {
        requestCloseProject(client);
      }
    },
  },
];

/** Register every project-lifecycle command on mount, unregister on unmount — mounted once from
 * `Shell.tsx`, alongside `useRegisterDefaultCommands`. */
export function useRegisterProjectCommands(): void {
  useEffect(() => {
    for (const command of PROJECT_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of PROJECT_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { PROJECT_COMMANDS };
