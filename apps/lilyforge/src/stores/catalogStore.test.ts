// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useCatalogStore } from './catalogStore.js';

function client(request: ReturnType<typeof vi.fn>) {
  return { request } as never;
}

describe('catalogStore', () => {
  beforeEach(() => {
    useCatalogStore.getState().reset();
  });

  it('sends the query the panel composed, and keeps the version the answer described', async () => {
    const request = vi.fn().mockResolvedValue({
      entries: [{ kind: 'property', name: 'thickness', summary: 'How thick.' }],
      total: 1,
      version: '2.24.4',
      'exact-version': true,
    });
    useCatalogStore.getState().setQuery({ text: 'thick', kind: 'property', grob: 'Stem' });
    await useCatalogStore.getState().search(client(request));

    expect(request).toHaveBeenCalledWith('catalog/search', {
      text: 'thick',
      kind: 'property',
      grob: 'Stem',
      limit: 100,
    });
    expect(useCatalogStore.getState().entries).toHaveLength(1);
    expect(useCatalogStore.getState().version).toBe('2.24.4');
    expect(useCatalogStore.getState().exactVersion).toBe(true);
  });

  it('records an approximate answer as approximate rather than hiding it', async () => {
    const request = vi.fn().mockResolvedValue({
      entries: [],
      total: 0,
      version: '2.24.4',
      'exact-version': false,
    });
    await useCatalogStore.getState().search(client(request));
    expect(useCatalogStore.getState().exactVersion).toBe(false);
    expect(useCatalogStore.getState().version).toBe('2.24.4');
  });

  it('setQuery changes only the fields it was given', () => {
    useCatalogStore.getState().setQuery({ text: 'a', kind: 'grob', grob: 'Stem' });
    useCatalogStore.getState().setQuery({ text: 'ab' });
    expect(useCatalogStore.getState().kind).toBe('grob');
    expect(useCatalogStore.getState().grob).toBe('Stem');
    // `null` is a real value for both — "every kind", "every grob" — and must not read as absent.
    useCatalogStore.getState().setQuery({ kind: null, grob: null });
    expect(useCatalogStore.getState().kind).toBeNull();
    expect(useCatalogStore.getState().grob).toBeNull();
    expect(useCatalogStore.getState().text).toBe('ab');
  });

  it('does not let a slower answer overwrite a newer selection', async () => {
    let resolveFirst: ((value: unknown) => void) | undefined;
    const request = vi
      .fn()
      .mockImplementationOnce(
        () => new Promise((resolve) => { resolveFirst = resolve; }),
      )
      .mockResolvedValueOnce({
        grob: { name: 'Stem', class: 'Item', description: '', interfaces: [], accepts: [], properties: [] },
        version: '2.24.4',
        'exact-version': true,
      });

    const slow = useCatalogStore.getState().select(client(request), { kind: 'grob', name: 'NoteHead' });
    await useCatalogStore.getState().select(client(request), { kind: 'grob', name: 'Stem' });
    resolveFirst?.({
      grob: { name: 'NoteHead', class: 'Item', description: '', interfaces: [], accepts: [], properties: [] },
      version: '2.24.4',
      'exact-version': true,
    });
    await slow;

    expect(useCatalogStore.getState().selection?.name).toBe('Stem');
    expect(useCatalogStore.getState().detail?.grob?.name).toBe('Stem');
  });

  it('clears the detail when the selection is cleared', async () => {
    const request = vi.fn().mockResolvedValue({ version: '2.24.4', 'exact-version': true });
    await useCatalogStore.getState().select(client(request), { kind: 'grob', name: 'Stem' });
    await useCatalogStore.getState().select(client(request), null);
    expect(useCatalogStore.getState().selection).toBeNull();
    expect(useCatalogStore.getState().detail).toBeNull();
  });

  it('reports a failed search as an error rather than as an empty catalog', async () => {
    const request = vi.fn().mockRejectedValue(new Error('no toolchain'));
    await useCatalogStore.getState().search(client(request));
    expect(useCatalogStore.getState().status).toBe('error');
    expect(useCatalogStore.getState().entries).toEqual([]);
  });
});
