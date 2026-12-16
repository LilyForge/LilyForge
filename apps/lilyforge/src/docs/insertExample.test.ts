// SPDX-License-Identifier: GPL-3.0-or-later

import type * as monaco from 'monaco-editor';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { insertExample, insertTarget } from './insertExample.js';

function editor(options: { readOnly?: boolean } = {}) {
  const selection = { startLineNumber: 3, startColumn: 1, endLineNumber: 3, endColumn: 1 };
  const calls: string[] = [];
  const fake = {
    getModel: () => ({}),
    getRawOptions: () => ({ readOnly: options.readOnly ?? false }),
    getSelection: () => selection,
    pushUndoStop: vi.fn(() => calls.push('undo-stop')),
    executeEdits: vi.fn(() => {
      calls.push('edit');
      return true;
    }),
    focus: vi.fn(),
    trigger: vi.fn(),
  };
  return { fake, selection, calls };
}

describe('insertExample', () => {
  beforeEach(() => {
    useActiveEditorStore.setState({ editors: {} });
  });

  it('replaces the selection with the example as one undoable plain edit', () => {
    const { fake, selection, calls } = editor();
    useActiveEditorStore
      .getState()
      .register('primary', fake as unknown as monaco.editor.IStandaloneCodeEditor);

    const source = "\\relative { c'4 $x }";
    expect(insertExample(source)).toBe(true);

    expect(fake.executeEdits).toHaveBeenCalledWith('lilyforge.docs.insertExample', [
      { range: selection, text: source, forceMoveMarkers: true },
    ]);
    expect(calls).toEqual(['undo-stop', 'edit', 'undo-stop']);
    // Never the snippet controller, which would read `$x` as a placeholder.
    expect(fake.trigger).not.toHaveBeenCalled();
    expect(fake.focus).toHaveBeenCalledOnce();
  });

  it('offers nothing when no editor is open or the open one is read-only', () => {
    expect(insertTarget()).toBeUndefined();
    expect(insertExample('{ c4 }')).toBe(false);

    const { fake } = editor({ readOnly: true });
    useActiveEditorStore
      .getState()
      .register('primary', fake as unknown as monaco.editor.IStandaloneCodeEditor);
    expect(insertTarget()).toBeUndefined();
    expect(insertExample('{ c4 }')).toBe(false);
    expect(fake.executeEdits).not.toHaveBeenCalled();
  });
});
