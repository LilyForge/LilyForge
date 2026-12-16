// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, expect, it } from 'vitest';
import * as monaco from 'monaco-editor/editor/editor.api';
import { revision } from '../transform/transformRequest.js';
import { applyProposal } from './applyProposal.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
afterEach(() => { useTabsStore.getState().closeAll(); });
it('refuses to apply a disk-based proposal to a changed live buffer', async () => {
  const model = monaco.editor.createModel('{ c4 }', undefined, monaco.Uri.file('/project/score.ly'));
  // A model with no line break yet takes the platform's, which is CRLF on Windows.
  model.setEOL(monaco.editor.EndOfLineSequence.LF);
  useTabsStore.getState().openInGroup('primary', {path: 'score.ly', model, savedVersionId: model.getAlternativeVersionId(), lineEnding: 'lf', hasBom: false});
  const proposal = {
    form: 'tweak' as const, file: 'file:///project/score.ly', 'source-revision': 1, 'base-revision': revision('{ c4 }'),
    edits: [{ uri: 'file:///project/score.ly', range: {start:{line:0,character:2},end:{line:0,character:2}}, 'new-text': '\\tweak color #red ' }],
    diff: '', 'protected-non-targets': [], rationale: '', verification: {kind:'not-run' as const},
  };
  model.applyEdits([{range: new monaco.Range(1, 1, 1, 1), text: '% inserted after the build\n'}]);
  const applied = await applyProposal({} as BridgeClient, {} as LspClient, '/project', 'primary', proposal);
  expect(applied).toBe(false);
  expect(model.getValue()).toBe('% inserted after the build\n{ c4 }');
});
