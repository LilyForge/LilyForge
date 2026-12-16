// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, expect, it, vi } from 'vitest';
import '../monaco/registerServices.js';
import * as monaco from 'monaco-editor/editor/editor.api';
// @ts-expect-error Monaco runtime service has no public declaration
import { StandaloneServices } from 'monaco-editor/editor/standalone/browser/standaloneServices.js';
// @ts-expect-error Monaco runtime service has no public declaration
import { IBulkEditService } from 'monaco-editor/editor/browser/services/bulkEditService.js';
// @ts-expect-error Monaco runtime service has no public declaration
import { ILanguageFeaturesService } from 'monaco-editor/editor/common/services/languageFeatures.js';
import { useTabsStore } from '../tabs/tabsStore.js';
import { registerLilyPondProviders } from './providers.js';
import type { LspClient } from './LspClient.js';
import type { BridgeClient } from '../../bridge/client.js';
import { LILYPOND_LANGUAGE_ID } from '../monaco/language/lilypond.monarch.js';
// Monaco's internal service tokens have no declaration; keep the untyped boundary here.
const services = StandaloneServices as unknown as { get(id: unknown): unknown };
function renameProvider(model: monaco.editor.ITextModel): monaco.languages.RenameProvider {
  const features = services.get(ILanguageFeaturesService as unknown) as {
    renameProvider: { ordered(model: monaco.editor.ITextModel): monaco.languages.RenameProvider[] };
  };
  const provider = features.renameProvider.ordered(model)[0];
  if (!provider) throw new Error('Expected the registered rename provider');
  return provider;
}
const bulkEdits = services.get(IBulkEditService as unknown) as {
  apply(edit: monaco.languages.WorkspaceEdit): Promise<{ isApplied: boolean }>;
};
const token = { isCancellationRequested: false, onCancellationRequested: () => ({ dispose() { /* inert token */ } }) };
afterEach(() => { useTabsStore.getState().closeAll(); for (const model of monaco.editor.getModels()) model.dispose(); });
it('applies a cross-file rename when an included file has no open model', async () => {
  monaco.languages.register({ id: LILYPOND_LANGUAGE_ID });
  const model = monaco.editor.createModel('music = { c4 }', LILYPOND_LANGUAGE_ID, monaco.Uri.file('/project/score.ly'));
  const range = { start: { line: 0, character: 0 }, end: { line: 0, character: 5 } };
  const lsp = { didOpen: vi.fn(), didChange: vi.fn(), rename: vi.fn().mockResolvedValue({ changes: {
    'file:///project/score.ly': [{ range, newText: 'melody' }],
    'file:///project/part.ily': [{ range, newText: 'melody' }],
  } }) } as unknown as LspClient;
  const registration = registerLilyPondProviders(lsp, {tokenTypes: [], tokenModifiers: []}, { request: vi.fn().mockResolvedValue({ content: 'music = { d4 }', 'line-ending': 'lf', 'has-bom': false }) } as unknown as BridgeClient, '/project');
  try {
    const provider = renameProvider(model);
    const edits = await provider.provideRenameEdits(model, new monaco.Position(1, 2), 'melody', token);
    if (!edits) throw new Error('Expected rename edits');
    await expect(bulkEdits.apply(edits)).resolves.toMatchObject({ isApplied: true });
    expect(model.getValue()).toBe('melody = { c4 }');
    expect(monaco.editor.getModel(monaco.Uri.file('/project/part.ily'))?.getValue()).toBe('melody = { d4 }');
  } finally { registration.dispose(); }
});

it('refuses a rename if an already open target changes while the server computes edits', async () => {
  monaco.languages.register({ id: LILYPOND_LANGUAGE_ID });
  const model = monaco.editor.createModel('music = { c4 }', LILYPOND_LANGUAGE_ID, monaco.Uri.file('/project/score.ly'));
  const target = monaco.editor.createModel('music = { d4 }', LILYPOND_LANGUAGE_ID, monaco.Uri.file('/project/part.ily'));
  let resolve!: (value: unknown) => void;
  const lsp = { rename: vi.fn(() => new Promise((done) => { resolve = done; })) } as unknown as LspClient;
  const registration = registerLilyPondProviders(lsp, { tokenTypes: [], tokenModifiers: [] }, {} as BridgeClient, '/project');
  try {
    const provider = renameProvider(model);
    const pending = provider.provideRenameEdits(model, new monaco.Position(1, 2), 'melody', token);
    target.setValue('% newer\nmusic = { d4 }');
    resolve({ changes: { 'file:///project/part.ily': [{ range: { start: { line: 0, character: 0 }, end: { line: 0, character: 5 } }, newText: 'melody' }] } });
    const result = await pending;
    if (!result) throw new Error('Expected a rename refusal');
    expect(result.edits).toEqual([]);
    expect(result.rejectReason).toBeTruthy();
    expect(target.getValue()).toBe('% newer\nmusic = { d4 }');
  } finally { registration.dispose(); }
});
