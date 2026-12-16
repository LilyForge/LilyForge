// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient, WorkspaceSearchMatch } from '../editor/lsp/LspClient.js';
import { searchWorkspace, replaceMatches, undoReplace } from './searchActions.js';

function mockLsp(): { lsp: LspClient; workspaceSearch: ReturnType<typeof vi.fn> } {
  const workspaceSearch = vi.fn();
  return { lsp: { workspaceSearch } as unknown as LspClient, workspaceSearch };
}

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

const range = { start: { line: 0, character: 0 }, end: { line: 0, character: 4 } };

describe('searchWorkspace', () => {
  it('dispatches ls/workspace-search with the query and options', async () => {
    const { lsp, workspaceSearch } = mockLsp();
    const result = { matches: [], truncated: false };
    workspaceSearch.mockResolvedValue(result);

    const returned = await searchWorkspace(lsp, 'melody', { isRegex: true, caseSensitive: false });

    expect(workspaceSearch).toHaveBeenCalledWith(
      {
        query: 'melody',
        isRegex: true,
        caseSensitive: false,
      },
      undefined,
    );
    expect(returned).toBe(result);
  });
});

describe('replaceMatches', () => {
  it('groups matches by uri into one FileEditDto per file', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ 'files-changed': ['file:///a.ly', 'file:///b.ly'] });
    const matches: WorkspaceSearchMatch[] = [
      { uri: 'file:///a.ly', range, revision: 'revision-1', lineText: 'melody' },
      { uri: 'file:///b.ly', range, revision: 'revision-1', lineText: 'melody' },
      { uri: 'file:///a.ly', range, revision: 'revision-1', lineText: 'melody again' },
    ];

    const result = await replaceMatches(client, matches, 'harmony');

    expect(request).toHaveBeenCalledWith('project/replace-in-files', {
      edits: [
        {
          uri: 'file:///a.ly',
          'base-revision': 'revision-1',
          edits: [
            { range, 'new-text': 'harmony' },
            { range, 'new-text': 'harmony' },
          ],
        },
        { uri: 'file:///b.ly', 'base-revision': 'revision-1', edits: [{ range, 'new-text': 'harmony' }] },
      ],
    });
    expect(result).toEqual(['file:///a.ly', 'file:///b.ly']);
  });

  it('propagates a refusal rather than swallowing it', async () => {
    const { client, request } = mockClient();
    const refusal = new Error('an edit is out of range');
    request.mockRejectedValue(refusal);
    await expect(replaceMatches(client, [{ uri: 'file:///a.ly', range, revision: 'revision-1', lineText: 'x' }], 'y')).rejects.toBe(
      refusal,
    );
  });
});

describe('undoReplace', () => {
  it('dispatches project/undo-replace with no params and unwraps files-restored', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ 'files-restored': ['file:///a.ly'] });

    const result = await undoReplace(client);

    expect(request).toHaveBeenCalledWith('project/undo-replace', undefined);
    expect(result).toEqual(['file:///a.ly']);
  });
});

it('refuses results without a captured revision before any disk request', async () => {
  const { client, request } = mockClient();
  await expect(replaceMatches(client, [{ uri: 'file:///a.ly', range, lineText: 'x' }], 'y')).rejects.toThrow();
  expect(request).not.toHaveBeenCalled();
});
