// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { applyPlan, type Plan } from './applyPlan.js';
import { revision } from './transformRequest.js';

function model(value: string) {
  return {
    getValue: () => value,
    pushEditOperations: vi.fn(),
    pushStackElement: vi.fn(),
  };
}

function openDocument(path: string, value: string) {
  const document = model(value);
  useTabsStore.setState({
    documents: {
      [path]: {
        path,
        model: document as unknown as import('monaco-editor').editor.ITextModel,
        savedVersionId: 1,
        lineEnding: 'lf',
        hasBom: false,
      },
    },
  });
  return document;
}

function plan(overrides: Partial<Plan> = {}): Plan {
  return {
    operation: 'move-definition',
    title: 'Move',
    summary: [],
    assumptions: [],
    diff: '--- never read by applyPlan ---',
    verification: { state: 'verified', events: 2, reason: null, mismatches: [] },
    applicable: true,
    changes: [
      {
        path: 'main.ly',
        created: false,
        'base-revision': revision('x = { c }\n'),
        edits: [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 9 } }, text: '\\include "x.ily"' }],
        'new-text': '\\include "x.ily"\n',
      },
      {
        path: 'x.ily',
        created: true,
        'base-revision': '',
        edits: [],
        'new-text': 'x = { c }\n',
      },
    ],
    'unit-revisions': [{ path: 'main.ly', revision: revision('x = { c }\n') }],
    ...overrides,
  };
}

// A unit where only `violin.ily` is edited, but `main.ly` and `definitions.ily` were read to plan it.
const MAIN = '\\include "definitions.ily"\n\\include "violin.ily"\n';
const DEFINITIONS = '\\language "italiano"\n';
const VIOLIN = "violin = { do'4 }\n";

function dependentPlan(): Plan {
  return plan({
    operation: 'transpose',
    changes: [
      {
        path: 'violin.ily',
        created: false,
        'base-revision': revision(VIOLIN),
        edits: [{ range: { start: { line: 0, character: 11 }, end: { line: 0, character: 14 } }, text: "re'" }],
        'new-text': "violin = { re'4 }\n",
      },
    ],
    'unit-revisions': [
      { path: 'main.ly', revision: revision(MAIN) },
      { path: 'definitions.ily', revision: revision(DEFINITIONS) },
      { path: 'violin.ily', revision: revision(VIOLIN) },
    ],
  });
}

function openDocuments(values: Record<string, string>) {
  const models: Record<string, ReturnType<typeof model>> = {};
  const documents: Record<string, unknown> = {};
  for (const [path, value] of Object.entries(values)) {
    models[path] = model(value);
    documents[path] = { path, model: models[path], savedVersionId: 1, lineEnding: 'lf', hasBom: false };
  }
  useTabsStore.setState({ documents: documents as never });
  return models;
}

describe('applyPlan and the documents a plan only read', () => {
  beforeEach(() => { useTabsStore.setState({ documents: {} }); });

  it('refuses before any write or edit when an open dependency changed after the preview', async () => {
    const models = openDocuments({ 'violin.ily': VIOLIN, 'definitions.ily': '\\language "english"\n' });
    const request = vi.fn();

    const outcome = await applyPlan({ request } as never, dependentPlan());

    expect(outcome).toEqual({ applied: false, reason: 'stale-dependency', message: null, path: 'definitions.ily' });
    expect(request).not.toHaveBeenCalled();
    expect(models['violin.ily']?.pushEditOperations).not.toHaveBeenCalled();
  });

  it('has the bridge verify a closed dependency on disk, and edits nothing when it changed', async () => {
    const models = openDocuments({ 'violin.ily': VIOLIN });
    const request = vi.fn().mockResolvedValue({
      written: [],
      transaction: null,
      refusal: { kind: 'stale-base', code: 'transform.refused.stale-dependency', message: '`definitions.ily`, which the transformation read, changed', path: 'definitions.ily', range: null },
      failure: null,
    });

    const outcome = await applyPlan({ request } as never, dependentPlan());

    // No file to write — `violin.ily` is open — but the closed dependencies must still be checked.
    expect(request).toHaveBeenCalledWith('transform/write', {
      files: [],
      dependencies: [
        { path: 'main.ly', revision: revision(MAIN) },
        { path: 'definitions.ily', revision: revision(DEFINITIONS) },
      ],
    });
    expect(outcome).toMatchObject({ applied: false, reason: 'stale-dependency', path: 'definitions.ily' });
    expect(models['violin.ily']?.pushEditOperations).not.toHaveBeenCalled();
  });

  it('is not invalidated by a file the plan did not read', async () => {
    const models = openDocuments({ 'violin.ily': VIOLIN, 'definitions.ily': DEFINITIONS, 'unrelated.ly': '{ d }\n' });
    const request = vi.fn().mockImplementation((method: string) => Promise.resolve(
      method === 'transform/write' ? { written: [], transaction: 't', refusal: null, failure: null } : {},
    ));

    const outcome = await applyPlan({ request } as never, dependentPlan());

    expect(outcome).toEqual({ applied: true, files: ['violin.ily'] });
    expect(request).toHaveBeenNthCalledWith(1, 'transform/write', { files: [], dependencies: [{ path: 'main.ly', revision: revision(MAIN) }] });
    expect(models['violin.ily']?.pushEditOperations).toHaveBeenCalledTimes(1);
  });

  it('rolls back when a dependency is edited, or an open one closed, while the bridge verifies', async () => {
    for (const race of ['edit', 'close'] as const) {
      openDocuments({ 'violin.ily': VIOLIN, 'definitions.ily': DEFINITIONS });
      const request = vi.fn().mockImplementation((method: string) => {
        if (method === 'transform/write') {
          if (race === 'edit') {
            openDocuments({ 'violin.ily': VIOLIN, 'definitions.ily': '\\language "english"\n' });
          } else {
            openDocuments({ 'violin.ily': VIOLIN });
          }
          return Promise.resolve({ written: [], transaction: 'r', refusal: null, failure: null });
        }
        return Promise.resolve({ restored: true, unrestored: [] });
      });

      const outcome = await applyPlan({ request } as never, dependentPlan());

      expect(outcome).toEqual({ applied: false, reason: 'stale-dependency', message: null, path: 'definitions.ily' });
      expect(request).toHaveBeenLastCalledWith('transform/rollback', { transaction: 'r' });
      const violin = useTabsStore.getState().documents['violin.ily']?.model as unknown as ReturnType<typeof model>;
      expect(violin.pushEditOperations).not.toHaveBeenCalled();
    }
  });
});

describe('applyPlan', () => {
  beforeEach(() => { useTabsStore.setState({ documents: {} }); });

  it('writes the files the editor does not hold, then edits the open model as one undo step', async () => {
    const document = openDocument('main.ly', 'x = { c }\n');
    const request = vi.fn().mockImplementation((method: string) => Promise.resolve(
      method === 'transform/write' ? { written: ['x.ily'], transaction: 't1', refusal: null, failure: null } : {},
    ));

    const outcome = await applyPlan({ request } as never, plan());

    expect(outcome).toEqual({ applied: true, files: ['main.ly', 'x.ily'] });
    expect(request).toHaveBeenNthCalledWith(1, 'transform/write', {
      files: [{ path: 'x.ily', 'base-revision': '', content: 'x = { c }\n' }],
      dependencies: [],
    });
    expect(request).toHaveBeenNthCalledWith(2, 'transform/finalize', { transaction: 't1' });
    expect(document.pushStackElement).toHaveBeenCalledTimes(2);
    const [, operations] = document.pushEditOperations.mock.calls[0] as [unknown, { range: unknown; text: string }[]];
    expect(operations[0]).toMatchObject({ text: '\\include "x.ily"', range: { startLineNumber: 1, startColumn: 1, endLineNumber: 1, endColumn: 10 } });
  });

  it('changes nothing anywhere when an open document moved on since the preview', async () => {
    const document = openDocument('main.ly', 'x = { d }\n');
    const request = vi.fn();

    const outcome = await applyPlan({ request } as never, plan());

    expect(outcome).toEqual({ applied: false, reason: 'stale', message: null, path: 'main.ly' });
    expect(request).not.toHaveBeenCalled();
    expect(document.pushEditOperations).not.toHaveBeenCalled();
  });

  it('rolls the written files back and edits nothing when an open model changes during the write', async () => {
    let value = 'x = { c }\n';
    const document = { getValue: () => value, pushEditOperations: vi.fn(), pushStackElement: vi.fn() };
    useTabsStore.setState({
      documents: {
        'main.ly': { path: 'main.ly', model: document as never, savedVersionId: 1, lineEnding: 'lf', hasBom: false },
      },
    });
    const request = vi.fn().mockImplementation((method: string) => {
      if (method === 'transform/write') {
        // The user types while the bridge writes.
        value = 'x = { c d }\n';
        return Promise.resolve({ written: ['x.ily'], transaction: 't2', refusal: null, failure: null });
      }
      return Promise.resolve({ restored: true, unrestored: [] });
    });

    const outcome = await applyPlan({ request } as never, plan());

    expect(outcome).toEqual({ applied: false, reason: 'stale', message: null, path: 'main.ly' });
    expect(request).toHaveBeenLastCalledWith('transform/rollback', { transaction: 't2' });
    expect(document.pushEditOperations).not.toHaveBeenCalled();
  });

  it('reports a rollback that could not restore a file by name', async () => {
    let value = 'x = { c }\n';
    const document = { getValue: () => value, pushEditOperations: vi.fn(), pushStackElement: vi.fn() };
    useTabsStore.setState({
      documents: {
        'main.ly': { path: 'main.ly', model: document as never, savedVersionId: 1, lineEnding: 'lf', hasBom: false },
      },
    });
    const request = vi.fn().mockImplementation((method: string) => {
      if (method === 'transform/write') {
        value = '';
        return Promise.resolve({ written: ['x.ily'], transaction: 't3', refusal: null, failure: null });
      }
      return Promise.resolve({ restored: false, unrestored: ['x.ily'] });
    });

    expect(await applyPlan({ request } as never, plan())).toMatchObject({
      applied: false,
      reason: 'write-failed',
      restored: false,
      unrestored: ['x.ily'],
    });
    expect(document.pushEditOperations).not.toHaveBeenCalled();
  });

  it('edits no model when a write fails partway, and says whether the files were restored', async () => {
    const document = openDocument('main.ly', 'x = { c }\n');
    const request = vi.fn().mockResolvedValue({
      written: [],
      transaction: null,
      refusal: null,
      failure: { path: 'x.ily', message: 'permission denied', restored: true, unrestored: [] },
    });

    expect(await applyPlan({ request } as never, plan())).toEqual({
      applied: false,
      reason: 'write-failed',
      message: 'permission denied',
      path: 'x.ily',
      restored: true,
      unrestored: [],
    });
    expect(request).toHaveBeenCalledTimes(1);
    expect(document.pushEditOperations).not.toHaveBeenCalled();
  });

  it('edits no model when the bridge refuses a write, and never applies a failed plan', async () => {
    const document = openDocument('main.ly', 'x = { c }\n');
    const request = vi.fn().mockResolvedValue({ written: [], refusal: { kind: 'stale-base', code: 'transform.refused.stale-base', message: '`x.ily` exists now', path: 'x.ily', range: null } });

    expect(await applyPlan({ request } as never, plan())).toMatchObject({ applied: false, reason: 'write-refused', path: 'x.ily' });
    expect(document.pushEditOperations).not.toHaveBeenCalled();

    expect(await applyPlan({ request } as never, plan({ applicable: false }))).toMatchObject({ applied: false, reason: 'not-applicable' });
  });
});
