// SPDX-License-Identifier: GPL-3.0-or-later

import * as monaco from 'monaco-editor';
import { afterEach, describe, expect, it } from 'vitest';

import '../editor/monaco/registerServices.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { insertSnippetBody } from './insertSnippet.js';

/**
 * On a real standalone editor, with the contributions the application registers: a fake editor that
 * records `trigger` passed while the real one inserted nothing, because the command it triggered does
 * not exist outside VS Code's workbench.
 */
describe('insertSnippetBody', () => {
  afterEach(() => {
    for (const editor of monaco.editor.getEditors()) editor.dispose();
    for (const model of monaco.editor.getModels()) model.dispose();
    useActiveEditorStore.setState({ editors: {} });
  });

  function openEditor(text: string): monaco.editor.IStandaloneCodeEditor {
    const model = monaco.editor.createModel(text, undefined, monaco.Uri.file('/score.ly'));
    const editor = monaco.editor.create(document.createElement('div'), { model });
    useActiveEditorStore.getState().register(useTabsStore.getState().activeGroupId, editor);
    return editor;
  }

  it('inserts the body with its placeholder defaults, undone in one step', async () => {
    const editor = openEditor('{  }\n');
    editor.setPosition({ lineNumber: 1, column: 3 });

    expect(insertSnippetBody('${1:c4}\\\\${2|pp,p,f|}$0')).toBe(true);
    expect(editor.getModel()?.getValue()).toBe('{ c4\\pp }\n');

    await editor.getModel()?.undo();
    expect(editor.getModel()?.getValue()).toBe('{  }\n');
  });

  it('does not insert when no editor is active', () => {
    expect(insertSnippetBody('$0')).toBe(false);
  });
});
