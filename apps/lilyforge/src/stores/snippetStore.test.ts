// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { insertableSnippets, useSnippetStore } from './snippetStore.js';

function client(request: ReturnType<typeof vi.fn>) {
  return { request } as never;
}

const DEFINITION = {
  scope: 'user' as const,
  effective: true,
  snippet: {
    id: 'user.crescendo',
    title: 'Crescendo',
    description: 'Dynamic spanner',
    tags: ['dynamic'],
    body: '${1:c4}\\< ${2:d4}\\!$0',
    modes: ['music' as const],
    'lilypond-version': null,
    enabled: true,
    'quick-insert': ['spanners' as const],
    'follow-up': null,
  },
};

describe('snippetStore', () => {
  beforeEach(() => {
    useSnippetStore.setState({
      status: 'idle',
      list: { snippets: [], recoveries: [] },
      error: null,
      managerOpen: false,
      quickInsertOpen: false,
    });
  });

  it('loads the Rust-owned registry with the requested filters', async () => {
    const request = vi.fn().mockResolvedValue({ snippets: [DEFINITION], recoveries: [] });
    await useSnippetStore.getState().load(client(request), { mode: 'music', scope: 'user' });

    expect(request).toHaveBeenCalledWith('snippets/list', { mode: 'music', scope: 'user' });
    expect(useSnippetStore.getState().status).toBe('ready');
    expect(insertableSnippets()).toEqual([DEFINITION]);
  });

  it('replaces the registry with the mutation result', async () => {
    const request = vi.fn().mockResolvedValue({
      list: { snippets: [DEFINITION], recoveries: [] },
      exported: null,
    });
    const mutation = { action: 'delete' as const, scope: 'user' as const, id: 'obsolete' };
    await useSnippetStore.getState().mutate(client(request), mutation);

    expect(request).toHaveBeenCalledWith('snippets/mutate', mutation);
    expect(useSnippetStore.getState().list.snippets).toEqual([DEFINITION]);
  });

  it('opens and closes both snippet surfaces independently', () => {
    useSnippetStore.getState().openManager();
    useSnippetStore.getState().openQuickInsert();
    expect(useSnippetStore.getState()).toMatchObject({ managerOpen: true, quickInsertOpen: true });
    useSnippetStore.getState().closeManager();
    useSnippetStore.getState().closeQuickInsert();
    expect(useSnippetStore.getState()).toMatchObject({ managerOpen: false, quickInsertOpen: false });
  });
});
