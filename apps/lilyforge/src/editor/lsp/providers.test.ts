// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Covers the one thing in `providers.ts` that is not a straight Monaco↔LSP shape translation: the
 * editor opener that gives standalone Monaco the cross-file navigation it has no default for
 * (`registerEditorOpener`'s own block there has the full story). Monaco itself is mocked — the
 * assertion is about which registration is made and what it does with a resource, not about
 * anything the real editor renders.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type * as monaco from 'monaco-editor/editor/editor.api';
import { useTabsStore } from '../tabs/tabsStore.js';
import { useActiveEditorStore } from '../tabs/activeEditorStore.js';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from './LspClient.js';

const { openFileAtPosition } = vi.hoisted(() => ({
  openFileAtPosition: vi.fn<() => Promise<void>>(() => Promise.resolve()),
}));

vi.mock('../sync/fileSync.js', () => ({ openFileAtPosition }));

/** Every `monaco.languages.register*Provider` call `registerLilyPondProviders` makes is beside
 * the point here, and every enum member it reads at module load (`CompletionItemKind.Text`, …)
 * only has to exist — the proxies below satisfy both without listing Monaco's whole surface, and
 * hold onto the two openers, which are what this file actually tests. */
const { openers } = vi.hoisted(() => {
  const openers: {
    editor?: monaco.editor.ICodeEditorOpener;
    link?: monaco.editor.ILinkOpener;
    command?: string;
  } = {};
  return { openers };
});

vi.mock('monaco-editor/editor/editor.api', () => {
  const disposable = { dispose: () => { /* nothing registered to release */ } };
  return {
    languages: new Proxy(
      {},
      {
        get: (_target, key) =>
          (typeof key === 'string' && key.startsWith('register')
            ? () => disposable
            : new Proxy({}, { get: () => 0 })),
      },
    ),
    editor: {
      registerCommand: (id: string) => {
        openers.command = id;
        return disposable;
      },
      registerLinkOpener: (opener: monaco.editor.ILinkOpener) => {
        openers.link = opener;
        return disposable;
      },
      registerEditorOpener: (opener: monaco.editor.ICodeEditorOpener) => {
        openers.editor = opener;
        return disposable;
      },
      EndOfLineSequence: { LF: 0, CRLF: 1 },
    },
    Uri: { parse: (value: string) => value, file: (value: string) => value },
  };
});

const { registerLilyPondProviders } = await import('./providers.js');

const ROOT = '/scores/quartet';
const client = {} as LspClient;
const bridgeClient = {} as BridgeClient;

/** A `file:` resource shaped like the one Monaco hands an opener, without a real `monaco.Uri`. */
function fileResource(fsPath: string): monaco.Uri {
  return { scheme: 'file', fsPath } as monaco.Uri;
}

function editorInstance(): monaco.editor.IStandaloneCodeEditor {
  return {} as monaco.editor.IStandaloneCodeEditor;
}

describe('the editor opener', () => {
  beforeEach(() => {
    openFileAtPosition.mockClear();
    useTabsStore.getState().closeAll();
    for (const groupId of Object.keys(useActiveEditorStore.getState().editors)) {
      useActiveEditorStore.getState().unregister(groupId);
    }
    registerLilyPondProviders(client, { tokenTypes: [], tokenModifiers: [] }, bridgeClient, ROOT);
    expect(openers.command).toBe('lilyforge.openHelp');
  });

  it('opens a definition living in another file, at its own 0-based position', async () => {
    const source = editorInstance();
    useActiveEditorStore.getState().register('second', source);

    await expect(
      openers.editor?.openCodeEditor(source, fileResource(`${ROOT}/parts/violin.ily`), {
        startLineNumber: 12,
        startColumn: 5,
        endLineNumber: 12,
        endColumn: 11,
      }),
    ).resolves.toBe(true);

    expect(openFileAtPosition).toHaveBeenCalledWith(
      ROOT,
      'parts/violin.ily',
      { line: 11, character: 4 },
      // The split the navigation started in, not whichever group happens to be first.
      'second',
      bridgeClient,
      client,
    );
  });

  it('accepts a bare position, and falls back to the active group for an unregistered editor', async () => {
    await expect(
      openers.editor?.openCodeEditor(editorInstance(), fileResource(`${ROOT}/score.ly`), {
        lineNumber: 3,
        column: 1,
      }),
    ).resolves.toBe(true);

    expect(openFileAtPosition).toHaveBeenCalledWith(
      ROOT,
      'score.ly',
      { line: 2, character: 0 },
      useTabsStore.getState().activeGroupId,
      bridgeClient,
      client,
    );
  });

  it('leaves a non-`file:` resource to Monaco', () => {
    expect(
      openers.editor?.openCodeEditor(editorInstance(), { scheme: 'https', fsPath: '' } as monaco.Uri, undefined),
    ).toBe(false);
    expect(openFileAtPosition).not.toHaveBeenCalled();
  });

  it('reports a file it could not open, rather than claiming the navigation happened', async () => {
    openFileAtPosition.mockRejectedValueOnce(new Error('no such file'));

    await expect(
      openers.editor?.openCodeEditor(editorInstance(), fileResource('/elsewhere/other.ly'), undefined),
    ).resolves.toBe(false);
  });
});
