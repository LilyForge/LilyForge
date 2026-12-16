// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { locationKey, useNavigationStore, type NavigationLocation } from './navigationStore.js';

// The store's jumps reach the editor, the preview and the Grob Inspector. This suite is about the
// *history*: which entry is current, what Back and Forward move to, and what is recorded — so the
// jump itself is stubbed out, and `performJump`'s own routing is exercised where those modules are.
const noop = (): Promise<void> => Promise.resolve();
vi.mock('./jumps.js', () => ({ jumpToPreviewPage: vi.fn(noop), jumpToGrob: vi.fn(noop) }));
vi.mock('../editor/sync/fileSync.js', () => ({
  openFile: vi.fn(noop),
  openFileAtPosition: vi.fn(noop),
}));

function file(path: string, line?: number): NavigationLocation {
  return {
    kind: 'file',
    path,
    position: line === undefined ? undefined : { line, character: 0 },
    label: path,
  };
}

function current(): NavigationLocation | undefined {
  const store = useNavigationStore.getState();
  return store.history[store.index];
}

describe('navigationStore', () => {
  beforeEach(() => {
    useNavigationStore.getState().clear();
  });

  it('starts empty, and neither direction moves', async () => {
    expect(useNavigationStore.getState().index).toBe(-1);
    await useNavigationStore.getState().back();
    await useNavigationStore.getState().forward();
    expect(useNavigationStore.getState().index).toBe(-1);
  });

  it('records each new place and leaves the index on the newest', () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record(file('/b.ly'));
    expect(useNavigationStore.getState().history).toHaveLength(2);
    expect(current()).toEqual(file('/b.ly'));
  });

  it('replaces rather than pushes when the place is the one already current', () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly', 3));
    // The same line, a different column: the user moved the caret, they did not jump.
    store.record({ kind: 'file', path: '/a.ly', position: { line: 3, character: 9 }, label: '/a.ly' });
    expect(useNavigationStore.getState().history).toHaveLength(1);
    const latest = current();
    expect(latest?.kind === 'file' ? latest.position?.character : undefined).toBe(9);
  });

  it('treats a different line in the same file as a different place', () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly', 3));
    store.record(file('/a.ly', 40));
    expect(useNavigationStore.getState().history).toHaveLength(2);
  });

  it('walks back and forward over the same entries', async () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record(file('/b.ly'));
    store.record(file('/c.ly'));

    await useNavigationStore.getState().back();
    expect(current()).toEqual(file('/b.ly'));
    await useNavigationStore.getState().back();
    expect(current()).toEqual(file('/a.ly'));
    // At the start, Back does nothing rather than wrapping or clearing.
    await useNavigationStore.getState().back();
    expect(current()).toEqual(file('/a.ly'));

    await useNavigationStore.getState().forward();
    expect(current()).toEqual(file('/b.ly'));
    await useNavigationStore.getState().forward();
    expect(current()).toEqual(file('/c.ly'));
    await useNavigationStore.getState().forward();
    expect(current()).toEqual(file('/c.ly'));
  });

  it('does not record what a replay visits — the reason Back twice is not a loop', async () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record(file('/b.ly'));
    await useNavigationStore.getState().back();
    expect(useNavigationStore.getState().history).toHaveLength(2);
    expect(useNavigationStore.getState().index).toBe(0);
    await useNavigationStore.getState().back();
    expect(useNavigationStore.getState().index).toBe(0);
  });

  it('drops the abandoned future when the user goes somewhere else after Back', async () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record(file('/b.ly'));
    store.record(file('/c.ly'));
    await useNavigationStore.getState().back();
    useNavigationStore.getState().record(file('/d.ly'));

    expect(useNavigationStore.getState().history.map((it) => it.label)).toEqual([
      '/a.ly',
      '/b.ly',
      '/d.ly',
    ]);
    await useNavigationStore.getState().forward();
    expect(current()).toEqual(file('/d.ly'));
  });

  it('carries preview and grob jumps in the same history', async () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record({ kind: 'preview', target: 'score.ly::draft', page: 4, fraction: 0, label: 'p. 4' });
    store.record({
      kind: 'grob',
      build: 'b1',
      grob: {
        'grob-type': 'NoteHead',
        'context-path': ['Staff'],
        moment: { main: { numer: 1, denom: 4 }, grace: { numer: 0, denom: 1 } },
        ordinal: 0,
      },
      label: 'NoteHead',
    });
    expect(useNavigationStore.getState().history.map((it) => it.kind)).toEqual([
      'file',
      'preview',
      'grob',
    ]);
    await useNavigationStore.getState().back();
    expect(current()?.kind).toBe('preview');
  });

  it('lists distinct recent places, most recent first', () => {
    const store = useNavigationStore.getState();
    store.record(file('/a.ly'));
    store.record(file('/b.ly'));
    store.record(file('/a.ly'));
    expect(useNavigationStore.getState().recent().map((it) => it.label)).toEqual(['/a.ly', '/b.ly']);
  });

  it('forgets everything when the project changes', () => {
    useNavigationStore.getState().record(file('/a.ly'));
    useNavigationStore.getState().clear();
    expect(useNavigationStore.getState().history).toEqual([]);
    expect(useNavigationStore.getState().index).toBe(-1);
  });

  it('caps the history, keeping the newest entries', () => {
    const store = useNavigationStore.getState();
    for (let i = 0; i < 60; i += 1) {
      store.record(file(`/f${String(i)}.ly`));
    }
    const history = useNavigationStore.getState().history;
    expect(history).toHaveLength(50);
    expect(history[history.length - 1]?.label).toBe('/f59.ly');
    expect(useNavigationStore.getState().index).toBe(49);
  });
});

describe('locationKey', () => {
  it('distinguishes the three kinds', () => {
    expect(locationKey(file('/a.ly', 1))).toBe('file:/a.ly:1');
    expect(
      locationKey({ kind: 'preview', target: 't', page: 2, fraction: 0.5, label: '' }),
    ).toBe('preview:t:2');
  });
});
