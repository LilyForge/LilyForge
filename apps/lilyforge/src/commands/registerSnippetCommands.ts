// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import { useSnippetStore } from '../stores/snippetStore.js';

const SNIPPET_COMMANDS: Command[] = [
  {
    id: 'snippets.manage',
    label: 'Snippets: Manage',
    category: 'Authoring',
    ideOnlyReason: 'Opens the interactive manager; `lilyforge snippet` provides list, render, validate, import and export headlessly.',
    run: () => { useSnippetStore.getState().openManager(); },
  },
  {
    id: 'snippets.quickInsert',
    label: 'Snippets: Quick Insert',
    category: 'Authoring',
    defaultKeybinding: 'mod+shift+i',
    ideOnlyReason: 'Inserts into the live Monaco editor; `lilyforge snippet render <ID>` produces the same text headlessly.',
    run: () => { useSnippetStore.getState().openQuickInsert(); },
  },
];

export function useRegisterSnippetCommands(): void {
  useEffect(() => {
    for (const command of SNIPPET_COMMANDS) registerCommand(command);
    return () => { for (const command of SNIPPET_COMMANDS) unregisterCommand(command.id); };
  }, []);
}

export { SNIPPET_COMMANDS };
