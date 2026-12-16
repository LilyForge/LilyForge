// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The global navigation commands.
 *
 * # Everything here is keyboard-first
 *
 * Quick Open, Go to Symbol in Workspace, outline, breadcrumbs, include navigation and back/forward
 * all work **from the keyboard alone**. So each of these carries a
 * default keybinding, and each is a registered `Command` — which is what puts it in the Command
 * Palette and makes it rebindable, rather than a shortcut hard-wired into one component the way
 * Save once was.
 *
 * # Why these are `ideOnlyReason`
 *
 * Every one of them is *about the window*: a picker to open, a panel to focus, a history of places
 * this session has been. The things they navigate to are all reachable headlessly — `lilyforge
 * project files`, `lilyforge project includes`, an editor's own `+line` argument — but "go back to
 * where I was" presupposes a session that was somewhere, which a one-shot process never is.
 */

import { useEffect } from 'react';

import { useNavigationStore } from '../navigation/navigationStore.js';
import { useQuickOpenStore } from '../navigation/quickOpenStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';

const NAVIGATION_COMMANDS: Command[] = [
  {
    id: 'navigation.quickOpen',
    label: 'Go to File…',
    category: 'Navigation',
    defaultKeybinding: 'mod+p',
    ideOnlyReason:
      'Opens a picker over the files `project/list-files` already lists. `lilyforge project '
      + 'files` prints the same set; a picker is the window\'s form of it.',
    run: () => {
      useQuickOpenStore.getState().open('file');
    },
  },
  {
    id: 'navigation.goToSymbol',
    label: 'Go to Symbol in Workspace…',
    category: 'Navigation',
    defaultKeybinding: 'mod+t',
    ideOnlyReason:
      'Opens a picker over `workspace/symbol`. The symbols themselves come from `lilyls`, which '
      + 'a headless caller reaches through the language server directly.',
    run: () => {
      useQuickOpenStore.getState().open('symbol');
    },
  },
  {
    id: 'navigation.recentLocations',
    label: 'Go to Recent Location…',
    category: 'Navigation',
    defaultKeybinding: 'mod+alt+p',
    ideOnlyReason:
      'Lists the places this session has been. A one-shot process has been nowhere.',
    isEnabled: () => useNavigationStore.getState().history.length > 0,
    run: () => {
      useQuickOpenStore.getState().open('recent');
    },
  },
  {
    id: 'navigation.back',
    label: 'Navigate Back',
    category: 'Navigation',
    // Not `mod+[` — that is Monaco's own outdent. `alt+left` is the binding every editor with a
    // navigation history uses on Linux and Windows, and the one macOS leaves free here.
    defaultKeybinding: 'alt+left',
    ideOnlyReason: 'Replays a jump this session made. There is no session history to replay in a '
      + 'one-shot process.',
    isEnabled: () => useNavigationStore.getState().index > 0,
    run: async () => {
      await useNavigationStore.getState().back();
    },
  },
  {
    id: 'navigation.forward',
    label: 'Navigate Forward',
    category: 'Navigation',
    defaultKeybinding: 'alt+right',
    ideOnlyReason: 'The other half of `navigation.back`.',
    isEnabled: () => {
      const store = useNavigationStore.getState();
      return store.index >= 0 && store.index < store.history.length - 1;
    },
    run: async () => {
      await useNavigationStore.getState().forward();
    },
  },
  {
    id: 'navigation.showStructure',
    label: 'Show Outline and Includes',
    category: 'Navigation',
    defaultKeybinding: 'mod+alt+o',
    ideOnlyReason:
      'Focuses a panel. `lilyforge project includes --tree` prints the same include structure '
      + 'headlessly; there is no panel to focus in a shell.',
    run: () => {
      focusWorkbenchPanel('structure');
    },
  },
];

/** Register the navigation commands on mount — mounted once from `Shell.tsx`. */
export function useRegisterNavigationCommands(): void {
  useEffect(() => {
    for (const command of NAVIGATION_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of NAVIGATION_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { NAVIGATION_COMMANDS };
