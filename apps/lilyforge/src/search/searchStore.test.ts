// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import { useSearchStore } from './searchStore.js';

function mockLsp(): { lsp: LspClient; workspaceSearch: ReturnType<typeof vi.fn> } {
  const workspaceSearch = vi.fn();
  return { lsp: { workspaceSearch } as unknown as LspClient, workspaceSearch };
}

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

const range = { start: { line: 0, character: 0 }, end: { line: 0, character: 4 } };

beforeEach(() => {
  useSearchStore.setState({
    query: '',
    isRegex: false,
    caseSensitive: false,
    replacement: '',
    status: 'idle',
    matches: [],
    truncated: false,
    searchError: null,
    replaceStatus: 'idle',
    filesChanged: [],
    undoStatus: 'idle',
  });
});

describe('useSearchStore', () => {
  it('stays idle for an empty query', async () => {
    const { lsp, workspaceSearch } = mockLsp();
    await useSearchStore.getState().runSearch(lsp);
    expect(workspaceSearch).not.toHaveBeenCalled();
    expect(useSearchStore.getState().status).toBe('idle');
  });

  it('runs a search and loads the result, including a backend-reported regex error', async () => {
    const { lsp, workspaceSearch } = mockLsp();
    workspaceSearch.mockResolvedValue({ matches: [], truncated: false, error: 'bad regex' });
    useSearchStore.getState().setQuery('(unclosed');
    useSearchStore.getState().setIsRegex(true);

    await useSearchStore.getState().runSearch(lsp);

    expect(workspaceSearch).toHaveBeenCalledWith(
      {
        query: '(unclosed',
        isRegex: true,
        caseSensitive: false,
      },
      expect.any(Object),
    );
    expect(useSearchStore.getState().status).toBe('loaded');
    expect(useSearchStore.getState().searchError).toBe('bad regex');
  });

  it('degrades to error rather than throwing when the transport fails', async () => {
    const { lsp, workspaceSearch } = mockLsp();
    workspaceSearch.mockRejectedValue(new Error('boom'));
    useSearchStore.getState().setQuery('melody');

    await useSearchStore.getState().runSearch(lsp);

    expect(useSearchStore.getState().status).toBe('error');
  });

  it('cancels a superseded search and ignores its late result', async () => {
    const { lsp, workspaceSearch } = mockLsp();
    let resolveOld: ((value: unknown) => void) | undefined;
    let resolveNew: ((value: unknown) => void) | undefined;
    workspaceSearch
      .mockReturnValueOnce(new Promise((resolve) => { resolveOld = resolve; }))
      .mockReturnValueOnce(new Promise((resolve) => { resolveNew = resolve; }));

    useSearchStore.getState().setQuery('old');
    const oldSearch = useSearchStore.getState().runSearch(lsp);
    const firstCall = workspaceSearch.mock.calls[0] as unknown[] | undefined;
    const oldToken = firstCall?.[1] as { isCancellationRequested: boolean } | undefined;
    useSearchStore.getState().setQuery('new');
    const newSearch = useSearchStore.getState().runSearch(lsp);

    expect(oldToken?.isCancellationRequested).toBe(true);
    resolveNew?.({ matches: [{ uri: 'new.ly', range, revision: 'revision-1', lineText: 'new' }], truncated: false });
    await newSearch;
    resolveOld?.({ matches: [{ uri: 'old.ly', range, revision: 'revision-1', lineText: 'old' }], truncated: false });
    await oldSearch;

    expect(useSearchStore.getState().matches[0]?.uri).toBe('new.ly');
  });

  it('does nothing to apply when there are no matches', async () => {
    const { client, request } = mockClient();
    await useSearchStore.getState().applyReplace(client);
    expect(request).not.toHaveBeenCalled();
    expect(useSearchStore.getState().replaceStatus).toBe('idle');
  });

  it('applies a replace over the current matches and records the changed files', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ 'files-changed': ['file:///a.ly'] });
    useSearchStore.setState({
      matches: [{ uri: 'file:///a.ly', range, revision: 'revision-1', lineText: 'melody' }],
      replacement: 'harmony',
    });

    await useSearchStore.getState().applyReplace(client);

    expect(request).toHaveBeenCalledWith('project/replace-in-files', {
      edits: [{ uri: 'file:///a.ly', 'base-revision': 'revision-1', edits: [{ range, 'new-text': 'harmony' }] }],
    });
    expect(useSearchStore.getState().replaceStatus).toBe('applied');
    expect(useSearchStore.getState().filesChanged).toEqual(['file:///a.ly']);
  });

  it('undoes the most recent replace and clears filesChanged', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ 'files-restored': ['file:///a.ly'] });
    useSearchStore.setState({ filesChanged: ['file:///a.ly'], replaceStatus: 'applied' });

    await useSearchStore.getState().undo(client);

    expect(request).toHaveBeenCalledWith('project/undo-replace', undefined);
    expect(useSearchStore.getState().undoStatus).toBe('undone');
    expect(useSearchStore.getState().replaceStatus).toBe('idle');
    expect(useSearchStore.getState().filesChanged).toEqual([]);
  });
});

it('exposes a replacement failure and keeps the previous undo available', async () => {
  const { client, request } = mockClient();
  request.mockRejectedValue(new Error('file changed since search'));
  useSearchStore.setState({
    matches: [{ uri: 'file:///a.ly', range, revision: 'old', lineText: 'x' }],
    filesChanged: ['file:///previous.ly'],
  });
  await useSearchStore.getState().applyReplace(client);
  expect(useSearchStore.getState().operationError).toBe('file changed since search');
  expect(useSearchStore.getState().filesChanged).toEqual(['file:///previous.ly']);
});

it('invalidates old ranges as soon as search inputs change', () => {
  useSearchStore.setState({ matches: [{ uri: 'file:///a.ly', range, revision: 'old', lineText: 'x' }], status: 'loaded' });
  useSearchStore.getState().setQuery('different');
  expect(useSearchStore.getState().matches).toEqual([]);
  expect(useSearchStore.getState().status).toBe('idle');
});
