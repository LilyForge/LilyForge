// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Editor-tab commands with no headless `lilyforge` CLI equivalent by nature — closing and
 * reopening a tab is IDE-only tab management, not a build/project action — kept out of
 * `registerDefaultCommands.ts` (CLI-mirrored) and `registerProjectCommands.ts` (the project
 * open/close lifecycle) for the same reason those two are already kept apart from each other.
 */

import { useEffect } from 'react';
import { Command as LspCommand } from 'vscode-languageserver-protocol';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';
import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { openFile } from '../editor/sync/fileSync.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { log } from '../log.js';
import { lookUpInCatalog } from '../catalog/openCatalogEntry.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { CONTEXTUAL_HELP_COMMAND, openContextualHelp, parseContextualHelpTarget } from '../docs/contextualHelp.js';
import { toLspPosition, toTextDocumentIdentifier } from '../editor/lsp/positions.js';
import { useDocsStore } from '../stores/docsStore.js';
import i18next from '../i18n/index.js';

/** The identifier-shaped word the caret is on, or `undefined`. Monaco's own word definition for
 * this language, never a hand-rolled one — a LilyPond property is hyphenated (`bound-details`),
 * which most default word regexes split. */
function wordAtCursor(): string | undefined {
  const tabs = useTabsStore.getState();
  const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
  const position = editor?.getPosition();
  const model = editor?.getModel();
  if (!editor || !position || !model) {
    return undefined;
  }
  const word = model.getWordAtPosition(position)?.word;
  return word && word.trim() !== '' ? word : undefined;
}

/** The selected text when the selection is a single, non-blank line — the "from the
 * cursor/selection". A multi-line selection is a passage, not a symbol, and is not looked up. */
function selectedSymbol(): string | undefined {
  const tabs = useTabsStore.getState();
  const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
  const selection = editor?.getSelection();
  const model = editor?.getModel();
  if (!selection || !model || selection.isEmpty()) {
    return undefined;
  }
  if (selection.startLineNumber !== selection.endLineNumber) {
    return undefined;
  }
  const text = model.getValueInRange(selection).trim();
  return text === '' ? undefined : text;
}

const EDITOR_COMMANDS: Command[] = [
  {
    id: 'docs.showAtCursor',
    label: 'Documentation: Show for Symbol at Cursor',
    category: 'Authoring',
    defaultKeybinding: 'f1',
    ideOnlyReason:
      'Resolves the symbol under the live editor caret and opens the local documentation panel; '
      + '`lilyforge docs show <SYMBOL>` provides the headless lookup without a caret.',
    isEnabled: () => (selectedSymbol() ?? wordAtCursor()) !== undefined,
    run: async () => {
      const tabs = useTabsStore.getState();
      const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
      const model = editor?.getModel();
      const position = editor?.getPosition();
      const client = getCurrentLspClient();
      if (!editor || !model || !position || !client) {
        return;
      }
      const version = model.getVersionId();
      const selection = editor.getSelection();
      const at = toLspPosition(selection && !selection.isEmpty()
        ? selection.getStartPosition()
        : position);
      const actions = await client.codeAction({
        textDocument: toTextDocumentIdentifier(model),
        range: { start: at, end: at },
        context: { diagnostics: [] },
      });
      if (editor.getModel() !== model || model.getVersionId() !== version
        || !editor.getPosition()?.equals(position)) {
        return;
      }
      // Rust resolves the token in its compilation unit. A word-only manual lookup would
      // mistake user variables for identically named builtins (for example \lower).
      for (const action of actions ?? []) {
        const command = LspCommand.is(action) ? action : action.command;
        if (command?.command === CONTEXTUAL_HELP_COMMAND) {
          const target = parseContextualHelpTarget(command.arguments?.[0]);
          if (target) {
            openContextualHelp(target);
            return;
          }
        }
      }
      // Variables have source information in hover, rather than a builtin manual entry.
      await editor.getAction('editor.action.showHover')?.run();
    },
  },
  {
    id: 'docs.openReference',
    label: 'Documentation: Open Grob/Property/Context Reference',
    category: 'Authoring',
    ideOnlyReason:
      'Focuses the version-matched catalogue panel; `lilyforge catalog search|grob|property|'
      + 'interface|context` answers the same questions headlessly.',
    run: () => {
      // The reference *is* the catalogue: version-matched to the active toolchain, with every
      // grob, property, interface and context and the links between them. The Internals Reference
      // pages remain reachable from a manual section's own references.
      focusWorkbenchPanel('catalog');
    },
  },
  {
    id: 'docs.openLilyForgeManual',
    label: 'Documentation: Open LilyForge Manual',
    category: 'Authoring',
    ideOnlyReason:
      'Opens the embedded manual in the documentation panel; `lilyforge docs search <TEXT> '
      + '--manual lilyforge` and `lilyforge docs section <LINK> --manual lilyforge` read it headlessly.',
    run: () => {
      focusWorkbenchPanel('documentation');
      useDocsStore.getState().openLilyForgeManual();
    },
  },
  {
    id: 'help.inspectionTour',
    label: 'Help: Inspect a Slur',
    category: 'Help',
    ideOnlyReason:
      'Opens an offline worked example in the local manual; the same source and procedure are '
      + 'available in examples/inspection-tour for headless use.',
    run: () => {
      focusWorkbenchPanel('documentation');
      useDocsStore.getState().openInspectionTour();
    },
  },
  {
    id: 'docs.search',
    label: 'Documentation: Search LilyPond Documentation',
    category: 'Authoring',
    ideOnlyReason:
      'Focuses the dockable local-manual search surface; `lilyforge docs search <TEXT>` is its '
      + 'headless equivalent.',
    run: () => {
      focusWorkbenchPanel('documentation');
    },
  },
  {
    id: 'catalog.lookupAtCursor',
    label: 'Catalog: Look Up the Word at the Cursor',
    category: 'Inspection',
    defaultKeybinding: 'mod+alt+k',
    ideOnlyReason:
      'Reads the word under the caret in the open editor and searches the catalogue for it. '
      + '`lilyforge catalog search <TEXT>` is the same search; a caret is what a headless process '
      + 'does not have.',
    isEnabled: () => wordAtCursor() !== undefined,
    run: () => {
      const word = wordAtCursor();
      if (!word) {
        return;
      }
      // The "click from a diagnostic/hover to the relevant catalog entry", reached the way a
      // reader actually gets there: the Problems panel already puts the caret on the offending
      // token, and this turns that position into a catalogue query without guessing at the
      // diagnostic's wording. Searched rather than opened as an entry, because the word may be a
      // grob, a property, an interface or none of them, and the catalogue is what decides.
      lookUpInCatalog(word);
    },
  },
  {
    id: 'editor.reopenClosedTab',
    label: 'Editor: Reopen Closed Tab',
    category: 'Editor',
    defaultKeybinding: 'mod+shift+t',
    ideOnlyReason: 'Reopens a tab this session itself closed — there is no file on disk to name, so no CLI invocation could express it.',
    run: async () => {
      const client = getCurrentBridgeClient();
      const lsp = getCurrentLspClient();
      const root = useProjectStore.getState().project?.root;
      if (!client || !lsp || !root) {
        return;
      }
      const tabsStore = useTabsStore.getState();
      const entry = tabsStore.popClosedTab();
      if (!entry) {
        useNotificationsStore.getState().push({
          level: 'info',
          title: i18next.t('notices.noClosedTabs'),
        });
        return;
      }
      // The group it closed from may since have closed itself (a split closed, say) — falling
      // back to whichever group is active now is exactly what a fresh "open file" already does.
      const groupExists = tabsStore.groups.some((group) => group.id === entry.groupId);
      const targetGroupId = groupExists ? entry.groupId : tabsStore.activeGroupId;
      await openFile(root, entry.path, targetGroupId, client, lsp).catch((error: unknown) => {
        log.error('editor-commands', `could not reopen ${entry.path}`, error);
      });
    },
  },
];

export function useRegisterEditorCommands(): void {
  useEffect(() => {
    for (const command of EDITOR_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of EDITOR_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);
}

export { EDITOR_COMMANDS };
