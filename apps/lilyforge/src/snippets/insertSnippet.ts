// SPDX-License-Identifier: GPL-3.0-or-later

/** Insert through Monaco's native snippet controller as one undoable operation. */

import type * as monaco from 'monaco-editor';

import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';

/** Monaco's `SnippetController2` contribution id, and the part of it this module calls. */
const SNIPPET_CONTROLLER_ID = 'snippetController2';
interface SnippetController extends monaco.editor.IEditorContribution {
  insert(template: string): void;
}

/**
 * Insert `body` at the active editor's selection, placeholders and all, bracketed by undo stops.
 *
 * Through the controller itself rather than `editor.trigger(…, 'editor.action.insertSnippet', …)`:
 * that command is registered by VS Code's workbench, not by the standalone editor, so in Monaco the
 * trigger does nothing at all — which Quick Insert did, silently, until the real-desktop suite
 * (`e2e/specs/authoring/snippets.spec.ts`) inserted a snippet and read the document back. The
 * controller is registered by `suggestController`, which `editor/monaco/registerServices.ts`
 * imports.
 */
export function insertSnippetBody(body: string): boolean {
  const tabs = useTabsStore.getState();
  const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
  if (!editor?.getModel()) {
    return false;
  }
  const controller = editor.getContribution<SnippetController>(SNIPPET_CONTROLLER_ID);
  if (!controller) {
    return false;
  }
  editor.focus();
  controller.insert(body);
  return true;
}
