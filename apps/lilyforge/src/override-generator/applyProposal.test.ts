// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { revision } from '../transform/transformRequest.js';
import { applyProposal } from './applyProposal.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';

vi.mock('../editor/sync/fileSync.js', () => ({
  openFile: vi.fn().mockResolvedValue(undefined),
}));

describe('applyProposal', () => {
  it('applies every edit through pushEditOperations, converting 0-based DTO ranges to Monaco 1-based ranges, and never reads `diff`', async () => {
    const pushEditOperations = vi.fn();
    useTabsStore.setState({
      documents: {
        'score.ly': {
          path: 'score.ly',
          model: { pushEditOperations, pushStackElement: vi.fn(), uri: { toString: () => 'file:///project/score.ly' }, getValue: () => '{ c4 }' } as unknown as import('monaco-editor').editor.ITextModel,
          savedVersionId: 1,
          lineEnding: 'lf',
          hasBom: false,
        },
      },
    });

    const proposal = {
      form: 'tweak' as const,
      diff: '--- this must never be read by applyProposal ---',
      edits: [
        {
          uri: 'file:///project/score.ly',
          range: { start: { line: 1, character: 2 }, end: { line: 1, character: 5 } },
          'new-text': '\\override NoteHead.color = #red',
        },
      ],
      file: 'file:///project/score.ly',
      'protected-non-targets': [],
      rationale: 'test',
      verification: { kind: 'not-run' as const },
      'source-revision': 1, 'base-revision': revision('{ c4 }'),
    };

    const applied = await applyProposal(
      {} as BridgeClient,
      {} as LspClient,
      '/project',
      'group-1',
      proposal,
    );

    expect(applied).toBe(true);
    expect(pushEditOperations).toHaveBeenCalledTimes(1);
    const [, operations] = pushEditOperations.mock.calls[0] as [unknown, { range: unknown; text: string }[]];
    expect(operations).toHaveLength(1);
    expect(operations[0]?.text).toBe('\\override NoteHead.color = #red');
    // 0-based line 1/char 2..5 -> Monaco's 1-based lineNumber 2, columns 3..6.
    expect(operations[0]?.range).toMatchObject({
      startLineNumber: 2,
      startColumn: 3,
      endLineNumber: 2,
      endColumn: 6,
    });
  });

  it('returns false, applying nothing, when the target model cannot be resolved', async () => {
    useTabsStore.setState({ documents: {} });

    const proposal = {
      form: 'tweak' as const,
      diff: '',
      edits: [],
      file: 'file:///project/missing.ly',
      'protected-non-targets': [],
      rationale: '',
      verification: { kind: 'not-run' as const },
      'source-revision': 1, 'base-revision': revision('{ c4 }'),
    };

    const applied = await applyProposal(
      {} as BridgeClient,
      {} as LspClient,
      '/project',
      'group-1',
      proposal,
    );
    expect(applied).toBe(false);
  });
});
