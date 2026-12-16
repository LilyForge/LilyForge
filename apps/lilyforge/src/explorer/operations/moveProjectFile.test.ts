// SPDX-License-Identifier: GPL-3.0-or-later
import { afterEach, expect, it, vi } from 'vitest';
import * as monaco from 'monaco-editor/editor/editor.api';
import { moveProjectFile } from './moveProjectFile.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';

function source() {
  const model = monaco.editor.createModel('c4', undefined, monaco.Uri.file('/project/old.ly'));
  useTabsStore.getState().openInGroup('primary', { path: 'old.ly', model,
    savedVersionId: model.getAlternativeVersionId(), lineEnding: 'lf', hasBom: false });
  return model;
}
const lsp = { didOpen: vi.fn(), didChange: vi.fn() } as unknown as LspClient;
afterEach(() => { useTabsStore.getState().closeAll(); });

it('carries edits typed while the move is pending into the destination buffer', async () => {
  const model = source();
  let finishMove!: (value: unknown) => void;
  const request = vi.fn((method: string) => method === 'project/move-file'
    ? new Promise((resolve) => { finishMove = resolve; })
    : Promise.resolve({ content: 'c4', 'line-ending': 'lf', 'has-bom': false }));
  const moving = moveProjectFile({ client: { request } as unknown as BridgeClient, lsp, root: '/project' }, 'old.ly', 'new.ly');
  model.setValue('d4');
  finishMove({});
  expect(await moving).toBe(true);
  expect(useTabsStore.getState().documents['old.ly']).toBeUndefined();
  expect(useTabsStore.getState().documents['new.ly']?.model.getValue()).toBe('d4');
  expect(useTabsStore.getState().isDirty('new.ly')).toBe(true);
});

it('keeps the source buffer open when the moved file cannot be reopened', async () => {
  const model = source();
  const request = vi.fn().mockResolvedValueOnce({}).mockRejectedValueOnce(new Error('unreadable target'));
  expect(await moveProjectFile({ client: { request } as unknown as BridgeClient, lsp, root: '/project' }, 'old.ly', 'new.ly')).toBe(true);
  expect(model.isDisposed()).toBe(false);
  expect(useTabsStore.getState().documents['old.ly']?.model).toBe(model);
});
