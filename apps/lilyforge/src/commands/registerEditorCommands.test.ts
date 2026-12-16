// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';
import type * as monaco from 'monaco-editor';
import type * as lsp from 'vscode-languageserver-protocol';
import type { LspClient } from '../editor/lsp/LspClient.js';
import { setCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { useActiveEditorStore } from '../editor/tabs/activeEditorStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import * as contextualHelp from '../docs/contextualHelp.js';
import { EDITOR_COMMANDS } from './registerEditorCommands.js';

describe('every editor command states why it has no CLI equivalent', () => {
  it.each(EDITOR_COMMANDS)('$id sets a non-empty ideOnlyReason', (command) => {
    expect(command.ideOnlyReason).toBeTruthy();
  });
});

describe('contextual documentation at the caret', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    setCurrentLspClient(undefined);
    useActiveEditorStore.setState({ editors: {} });
  });

  function setup(actions: (lsp.CodeAction | lsp.Command)[] = []) {
    const codeAction = vi.fn().mockResolvedValue(actions);
    setCurrentLspClient({ codeAction } as unknown as LspClient);
    const model = { uri: { toString: () => 'file:///score.ly' }, getVersionId: vi.fn(() => 1) };
    const position = { lineNumber: 3, column: 8, equals: () => true };
    const showHover = vi.fn();
    const editor = {
      getModel: () => model,
      getPosition: () => position,
      getSelection: () => null,
      getAction: () => ({ run: showHover }),
    };
    useActiveEditorStore.getState().register(
      useTabsStore.getState().activeGroupId,
      editor as unknown as monaco.editor.IStandaloneCodeEditor,
    );
    const open = vi.spyOn(contextualHelp, 'openContextualHelp').mockImplementation(() => undefined);
    return { codeAction, model, position, showHover, open };
  }

  async function runHelp() {
    await EDITOR_COMMANDS.find((command) => command.id === 'docs.showAtCursor')?.run();
  }

  const builtinAction: lsp.CodeAction = {
    title: 'Open documentation',
    command: {
      title: 'Open documentation', command: 'lilyforge.openHelp',
      arguments: [{ kind: 'docs-symbol', symbol: 'lower' }],
    },
  };

  it('asks the server to resolve the caret before opening a manual', async () => {
    const { codeAction, open, showHover } = setup([builtinAction]);
    await runHelp();
    expect(codeAction).toHaveBeenCalledWith({
      textDocument: { uri: 'file:///score.ly' },
      range: { start: { line: 2, character: 7 }, end: { line: 2, character: 7 } },
      context: { diagnostics: [] },
    });
    expect(open).toHaveBeenCalledWith({ kind: 'docs-symbol', symbol: 'lower' });
    expect(showHover).not.toHaveBeenCalled();
  });

  it('shows source hover for a variable without looking up its builtin namesake', async () => {
    const { open, showHover } = setup();
    await runHelp();
    expect(open).not.toHaveBeenCalled();
    expect(showHover).toHaveBeenCalledOnce();
  });

  it('does not replace semantic resolution with a text lookup when disconnected', async () => {
    const { open, showHover } = setup();
    setCurrentLspClient(undefined);
    await runHelp();
    expect(open).not.toHaveBeenCalled();
    expect(showHover).not.toHaveBeenCalled();
  });

  it('discards documentation for an edited document', async () => {
    const { model, open, showHover } = setup([builtinAction]);
    model.getVersionId.mockReturnValueOnce(1).mockReturnValue(2);
    await runHelp();
    expect(open).not.toHaveBeenCalled();
    expect(showHover).not.toHaveBeenCalled();
  });

  it('discards documentation when the caret has moved', async () => {
    const { position, open, showHover } = setup([builtinAction]);
    position.equals = () => false;
    await runHelp();
    expect(open).not.toHaveBeenCalled();
    expect(showHover).not.toHaveBeenCalled();
  });
});
