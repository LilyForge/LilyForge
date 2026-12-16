// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useTransformStore } from './transformStore.js';

const CATALOG = {
  operations: [
    {
      id: 'transpose',
      family: 'pitch',
      title: 'Transpose',
      target: 'selection',
      'preserves-meaning': false,
      parameters: [
        { name: 'from', kind: 'pitch', required: true, choices: [], label: 'From' },
        { name: 'to', kind: 'pitch', required: true, choices: [], label: 'To' },
      ],
    },
    { id: 'to-absolute', family: 'pitch', title: 'Absolute', target: 'cursor', 'preserves-meaning': true, parameters: [] },
  ],
  languages: ['english'],
  contexts: ['Staff'],
  database: { version: '2.26.0', requested: '2.26.0', source: 'entry-directive' as const, exact: true, entry: 'main.ly' },
};

const TARGET = { path: 'main.ly', selection: { start: { line: 0, character: 2 }, end: { line: 0, character: 6 } } };

describe('transformStore', () => {
  beforeEach(() => {
    useTabsStore.setState({
      documents: {
        'main.ly': {
          path: 'main.ly',
          model: { getValue: () => '{ c4 d }\n' } as never,
          savedVersionId: 1,
          lineEnding: 'lf',
          hasBom: false,
        },
      },
    });
    useTransformStore.setState({ open: false, catalog: CATALOG, catalogPath: 'main.ly', remembered: {}, values: {}, result: null, status: 'idle' });
  });

  it('plans against the captured selection with every open buffer as an overlay', async () => {
    const request = vi.fn().mockResolvedValue({ plan: null, refusal: null });
    const store = useTransformStore.getState();
    store.openFor(TARGET, 'transpose');
    useTransformStore.getState().setValue('from', 'c');
    useTransformStore.getState().setValue('to', 'd');

    await useTransformStore.getState().plan({ request } as never);

    expect(request).toHaveBeenCalledWith('transform/plan', {
      path: 'main.ly',
      selection: TARGET.selection,
      operation: { operation: 'transpose', from: 'c', to: 'd' },
      overlays: [{ path: 'main.ly', content: '{ c4 d }\n' }],
    });
    expect(useTransformStore.getState().status).toBe('planned');
  });

  it('checks by re-sending the plan request with the bases the preview showed', async () => {
    const shown = {
      plan: {
        changes: [
          { path: 'main.ly', created: false, 'base-revision': 'aaaa', edits: [], 'new-text': '{ d4 e }\n' },
          { path: 'defs.ily', created: false, 'base-revision': 'bbbb', edits: [], 'new-text': 'x = 1\n' },
        ],
      },
      refusal: null,
    };
    const request = vi.fn().mockImplementation((method: string) => Promise.resolve(
      method === 'transform/plan' ? shown : { documents: [], stale: false, refusal: null },
    ));
    useTransformStore.getState().openFor(TARGET, 'transpose');
    useTransformStore.getState().setValue('from', 'c');
    useTransformStore.getState().setValue('to', 'd');
    await useTransformStore.getState().plan({ request } as never);

    await useTransformStore.getState().runCheck({ request } as never);

    // `defs.ily` is not open: its base is the bridge's to read, never re-read or blanked here.
    expect(request).toHaveBeenLastCalledWith('transform/check', {
      plan: {
        path: 'main.ly',
        selection: TARGET.selection,
        operation: { operation: 'transpose', from: 'c', to: 'd' },
        overlays: [{ path: 'main.ly', content: '{ c4 d }\n' }],
      },
      revisions: [
        { path: 'main.ly', 'base-revision': 'aaaa' },
        { path: 'defs.ily', 'base-revision': 'bbbb' },
      ],
    });
    expect(useTransformStore.getState().check).toEqual({ documents: [], stale: false, refusal: null });
  });

  it('reads the catalogue for the dialog’s own file, again when the file changes', async () => {
    useTransformStore.setState({ catalog: null, catalogPath: null });
    const request = vi.fn().mockResolvedValue(CATALOG);
    useTransformStore.getState().openFor(TARGET, 'transpose');
    await useTransformStore.getState().loadCatalog({ request } as never);
    await useTransformStore.getState().loadCatalog({ request } as never);
    expect(request).toHaveBeenCalledTimes(1);
    expect(request).toHaveBeenCalledWith('transform/catalog', {
      path: 'main.ly',
      overlays: [{ path: 'main.ly', content: '{ c4 d }\n' }],
    });

    useTransformStore.getState().openFor({ ...TARGET, path: 'violin.ily' }, 'transpose');
    await useTransformStore.getState().loadCatalog({ request } as never);
    expect(request).toHaveBeenCalledTimes(2);
    expect(useTransformStore.getState().catalogPath).toBe('violin.ily');
  });

  it('drops an answer that arrives after the parameters changed', async () => {
    let resolve: (value: unknown) => void = () => undefined;
    const request = vi.fn().mockReturnValue(new Promise((done) => { resolve = done; }));
    useTransformStore.getState().openFor(TARGET, 'to-absolute');
    const planning = useTransformStore.getState().plan({ request } as never);
    useTransformStore.getState().selectOperation('transpose');
    resolve({ plan: null, refusal: { kind: 'nothing-to-change', code: 'x', message: 'old', path: null, range: null } });
    await planning;

    expect(useTransformStore.getState().result).toBeNull();
  });

  it('remembers each operation’s parameters for the session, and nothing else', () => {
    const store = useTransformStore.getState();
    store.openFor(TARGET, 'transpose');
    useTransformStore.getState().setValue('from', 'c');
    useTransformStore.getState().close();
    useTransformStore.getState().openFor(TARGET, 'to-absolute');
    expect(useTransformStore.getState().values).toEqual({});
    useTransformStore.getState().selectOperation('transpose');
    expect(useTransformStore.getState().values).toEqual({ from: 'c' });
    expect(useTransformStore.getState().remembered).toEqual({ transpose: { from: 'c' } });
  });
});
