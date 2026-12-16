// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The *Insert example*: a manual's verbatim example put into the active editor.
 *
 * # A plain explicit edit, not a snippet
 *
 * The prompt allows insertion "only when insertion is a plain explicit source edit", and that is
 * what this is: the example's text replaces the selection as one `executeEdits` call bracketed by
 * undo stops, so a single undo removes it. It deliberately does not go through Monaco's snippet
 * controller, which `snippets/insertSnippet.ts` uses — that controller reads `$1` and `${…}` as
 * placeholders, and LilyPond source can contain a literal `$` (Scheme's `$variable` escape), which
 * a snippet insertion would silently rewrite.
 *
 * Only examples the bridge reports are offered, and it reports only `<pre class="verbatim">` blocks —
 * source the documentation build compiled into the image the manual prints beneath it.
 */

import type * as monaco from 'monaco-editor';

import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';

/** The editor an example would go into, or `undefined` when there is none that accepts edits. */
export function insertTarget(): monaco.editor.IStandaloneCodeEditor | undefined {
  const tabs = useTabsStore.getState();
  const editor = useActiveEditorStore.getState().editors[tabs.activeGroupId];
  if (!editor?.getModel() || editor.getRawOptions().readOnly === true) {
    return undefined;
  }
  return editor;
}

/** Insert `source` at the active editor's selection as one undoable edit. `false` when there is no
 * editor to insert into. */
export function insertExample(source: string): boolean {
  const editor = insertTarget();
  const selection = editor?.getSelection();
  if (!editor || !selection) {
    return false;
  }
  editor.pushUndoStop();
  editor.executeEdits('lilyforge.docs.insertExample', [
    { range: selection, text: source, forceMoveMarkers: true },
  ]);
  editor.pushUndoStop();
  editor.focus();
  return true;
}
