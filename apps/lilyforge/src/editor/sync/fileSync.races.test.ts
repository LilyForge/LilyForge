// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, expect, it, vi } from 'vitest';
import * as monaco from 'monaco-editor';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../lsp/LspClient.js';
import { useTabsStore } from '../tabs/tabsStore.js';
import { openFile, reloadFile, saveFile, watchExternalChanges } from './fileSync.js';
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}
function openDocument() {
  const model = monaco.editor.createModel('{ c4 }', undefined, monaco.Uri.file('/old/score.ly'));
  useTabsStore.getState().openInGroup('primary', {
    path: 'score.ly', model, savedVersionId: model.getAlternativeVersionId(), lineEnding: 'lf', hasBom: false,
  });
  return model;
}
afterEach(() => {
  useTabsStore.getState().closeAll();
  for (const model of monaco.editor.getModels()) model.dispose();
});
it('keeps edits made during an in-flight save dirty', async () => {
  const model = openDocument();
  model.applyEdits([{ range: new monaco.Range(1, 3, 1, 4), text: 'd' }]);
  const pending = deferred<unknown>();
  const request = vi.fn((_method: string, _params: {content: string}) => pending.promise);
  const saving = saveFile('score.ly', { request } as unknown as BridgeClient);
  model.applyEdits([{ range: new monaco.Range(1, 3, 1, 4), text: 'e' }]);
  pending.resolve({});
  await saving;
  expect(request.mock.calls[0]?.[1]?.content).toBe('{ d4 }');
  expect(model.getValue()).toBe('{ e4 }');
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);
});
it('does not silently reload after the user edits during the disk read', async () => {
  const model = openDocument();
  const pending = deferred<unknown>();
  let receive!: (event: unknown) => void;
  const client = {
    request: vi.fn(() => pending.promise),
    onEvent: (callback: typeof receive) => { receive = callback; return () => { /* mock subscription */ }; },
  } as unknown as BridgeClient;
  const onSilentReload = vi.fn();
  const onConflict = vi.fn();
  watchExternalChanges(client, { onSilentReload, onConflict });
  receive({ topic: 'project/file-changed', payload: { changed: [{ path: 'score.ly' }], removed: [] } });
  model.applyEdits([{ range: new monaco.Range(1, 3, 1, 4), text: 'e' }]);
  pending.resolve({ content: '{ d4 }' });
  await pending.promise;
  await Promise.resolve();
  expect(onSilentReload).not.toHaveBeenCalled();
  expect(onConflict).toHaveBeenCalledWith('score.ly');
});
it('does not reopen an old-project document after closing its project', async () => {
  const pending = deferred<unknown>();
  const client = { request: vi.fn(() => pending.promise) } as unknown as BridgeClient;
  const didOpen = vi.fn();
  const didChange = vi.fn();
  const lsp = { didOpen, didChange } as unknown as LspClient;
  const opening = openFile('/old', 'score.ly', 'primary', client, lsp);
  useTabsStore.getState().closeAll();
  pending.resolve({ content: '{ c4 }', 'line-ending': 'lf', 'has-bom': false });
  await opening;
  expect(useTabsStore.getState().documents['score.ly']).toBeUndefined();
});

it('serializes saves and keeps the newest submitted snapshot as the saved version', async () => {
  const model = openDocument();
  const first = deferred<unknown>();
  const second = deferred<unknown>();
  const request = vi.fn().mockReturnValueOnce(first.promise).mockReturnValueOnce(second.promise);
  const client = { request } as unknown as BridgeClient;
  model.setValue('{ d4 }');
  const savingFirst = saveFile('score.ly', client);
  model.setValue('{ e4 }');
  const savingSecond = saveFile('score.ly', client);
  expect(request).toHaveBeenCalledTimes(1);
  first.resolve({});
  await savingFirst;
  await Promise.resolve();
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);
  expect(request.mock.calls[1]?.[1]).toMatchObject({ content: '{ e4 }' });
  second.resolve({});
  await savingSecond;
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(false);
});

it('does not mark a reopened model clean when an older model finishes saving', async () => {
  const model = openDocument();
  model.setValue('{ d4 }');
  const pending = deferred<unknown>();
  const saving = saveFile('score.ly', { request: vi.fn(() => pending.promise) } as unknown as BridgeClient);
  useTabsStore.getState().closeAll();
  const reopened = openDocument();
  reopened.setValue('{ e4 }');
  pending.resolve({});
  await saving;
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);
});

it('shares a concurrently opened model without duplicate language subscriptions', async () => {
  const reads = [deferred<unknown>(), deferred<unknown>()] as const;
  const request = vi.fn().mockReturnValueOnce(reads[0].promise).mockReturnValueOnce(reads[1].promise);
  const client = { request } as unknown as BridgeClient;
  const didOpen = vi.fn();
  const didChange = vi.fn();
  const lsp = { didOpen, didChange } as unknown as LspClient;
  const first = openFile('/old', 'score.ly', 'primary', client, lsp);
  const second = openFile('/old', 'score.ly', 'primary', client, lsp);
  reads[0].resolve({ content: '{ c4 }', 'line-ending': 'lf', 'has-bom': false });
  await first;
  const model = useTabsStore.getState().documents['score.ly']?.model;
  if (!model) throw new Error('Expected the first open to create a model');
  model.setValue('{ d4 }');
  reads[1].resolve({ content: '{ c4 }', 'line-ending': 'lf', 'has-bom': false });
  await second;
  expect(didOpen).toHaveBeenCalledTimes(1);
  expect(model.getValue()).toBe('{ d4 }');
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);
  model.setValue('{ e4 }');
  expect(didChange).toHaveBeenCalledTimes(2);
});

it('ignores a watcher response after unsubscribing', async () => {
  openDocument();
  const pending = deferred<unknown>();
  let receive!: (event: unknown) => void;
  const client = { request: vi.fn(() => pending.promise), onEvent: (callback: typeof receive) => {
    receive = callback; return () => { /* mock subscription */ };
  } } as unknown as BridgeClient;
  const handlers = { onSilentReload: vi.fn(), onConflict: vi.fn() };
  const dispose = watchExternalChanges(client, handlers);
  receive({ topic: 'project/file-changed', payload: { changed: [{ path: 'score.ly' }], removed: [] } });
  dispose();
  pending.resolve({ content: '{ d4 }' });
  await pending.promise;
  await Promise.resolve();
  expect(handlers.onSilentReload).not.toHaveBeenCalled();
  expect(handlers.onConflict).not.toHaveBeenCalled();
});

it('refuses an explicit reload if typing continues during its disk read', async () => {
  const model = openDocument();
  model.setValue('{ d4 }');
  const pending = deferred<unknown>();
  const reloading = reloadFile('score.ly', { request: vi.fn(() => pending.promise) } as unknown as BridgeClient);
  model.setValue('{ e4 }');
  pending.resolve({ content: '{ c4 }', 'line-ending': 'lf', 'has-bom': false });
  await expect(reloading).rejects.toThrow('Document changed while reloading');
  expect(model.getValue()).toBe('{ e4 }');
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(true);
});

/** A watcher whose disk reads resolve only when the test says so, applying silent reloads to
 * `model` the way `EditorAreaPanel` does. */
function watchWithPendingReads(model: monaco.editor.ITextModel) {
  const reads: ReturnType<typeof deferred<unknown>>[] = [];
  let receive!: (event: unknown) => void;
  const client = {
    request: vi.fn(() => { const read = deferred<unknown>(); reads.push(read); return read.promise; }),
    onEvent: (callback: typeof receive) => { receive = callback; return () => { /* mock subscription */ }; },
  } as unknown as BridgeClient;
  const onConflict = vi.fn();
  const onSilentReload = vi.fn((path: string, content: string) => {
    if (model.getValue() !== content) {
      model.pushEditOperations([], [{ range: model.getFullModelRange(), text: content }], () => null);
    }
    useTabsStore.getState().markSaved(path, 'lf', false);
  });
  watchExternalChanges(client, { onSilentReload, onConflict });
  return {
    reads,
    onConflict,
    onSilentReload,
    changed: (...paths: string[]) => {
      receive({ topic: 'project/file-changed', payload: { changed: paths.map((path) => ({ path })), removed: [] } });
    },
    answer: async (index: number, content: string) => {
      const read = reads[index];
      if (!read) throw new Error(`Expected disk read ${String(index)} to have been requested`);
      read.resolve({ content });
      await read.promise;
      await Promise.resolve();
    },
  };
}

it.each([
  ['two reports', [['score.ly'], ['score.ly']]],
  ['one report naming it twice', [['score.ly', 'score.ly']]],
])('reloads a clean document without a conflict after %s', async (_name, reports) => {
  const model = openDocument();
  const watcher = watchWithPendingReads(model);
  for (const paths of reports) watcher.changed(...paths);
  await watcher.answer(0, '{ d4 }');
  await watcher.answer(1, '{ d4 }');
  expect(watcher.onConflict).not.toHaveBeenCalled();
  expect(model.getValue()).toBe('{ d4 }');
  expect(useTabsStore.getState().isDirty('score.ly')).toBe(false);
});

it('does not let an older disk read overwrite a newer one that answered first', async () => {
  const model = openDocument();
  const watcher = watchWithPendingReads(model);
  watcher.changed('score.ly');
  watcher.changed('score.ly');
  await watcher.answer(1, '{ e4 }');
  await watcher.answer(0, '{ d4 }');
  expect(watcher.onConflict).not.toHaveBeenCalled();
  expect(model.getValue()).toBe('{ e4 }');
});

it('reads again when a clean buffer moved on during the disk read', async () => {
  const model = openDocument();
  const watcher = watchWithPendingReads(model);
  watcher.changed('score.ly');
  // Typed and saved while the read was in flight: clean again, but the answer may predate it.
  model.applyEdits([{ range: new monaco.Range(1, 3, 1, 4), text: 'e' }]);
  useTabsStore.getState().markSaved('score.ly', 'lf', false);
  await watcher.answer(0, '{ d4 }');
  expect(watcher.onSilentReload).not.toHaveBeenCalled();
  expect(model.getValue()).toBe('{ e4 }');
  await watcher.answer(1, '{ e4 }');
  expect(watcher.onConflict).not.toHaveBeenCalled();
  expect(watcher.onSilentReload).toHaveBeenCalledTimes(1);
  expect(model.getValue()).toBe('{ e4 }');
});

it('still reports a conflict when the user types between two change reports', async () => {
  const model = openDocument();
  const watcher = watchWithPendingReads(model);
  watcher.changed('score.ly');
  model.applyEdits([{ range: new monaco.Range(1, 3, 1, 4), text: 'e' }]);
  watcher.changed('score.ly');
  await watcher.answer(0, '{ d4 }');
  expect(watcher.onConflict).toHaveBeenCalledWith('score.ly');
  expect(watcher.onSilentReload).not.toHaveBeenCalled();
  expect(model.getValue()).toBe('{ e4 }');
});
