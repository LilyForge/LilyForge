// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Apply an `OverrideProposalDto`'s own `edits` —
 * exclusively, never `diff` — to the target Monaco model. Opens the target file first if it is not
 * already open (`editor/sync/fileSync.ts::openFile`, never a second "open a file" implementation),
 * then `pushEditOperations` — Monaco's own per-document undo stack absorbs this as one atomic
 * entry natively (the "reversible in one action"), so nothing here builds a second undo
 * mechanism.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type { traceProposeResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import { openFile } from '../editor/sync/fileSync.js';
import { fromLspRange } from '../editor/lsp/positions.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { revision } from '../transform/transformRequest.js';
import { relativeToRoot } from '../build/output/logLines.js';

/** Applies `proposal.edits` to its own target file, opening it first if needed. Every edit in
 * `proposal.edits` names the same `file` (`OverrideProposalDto`'s own contract — a single-file
 * proposal, `grobtrace::override_gen`'s own documented scope), so this resolves one model, once.
 *
 * @returns whether the edits were applied. An unresolved target, a project switch, or a source
 * revision that no longer matches the proposal leaves the model untouched and returns `false`.
 */
export async function applyProposal(
  client: BridgeClient,
  lsp: LspClient,
  root: string,
  groupId: string,
  proposal: traceProposeResult.OverrideProposalDto,
): Promise<boolean> {
  const epoch = useTabsStore.getState().epoch;
  const path = relativeToRoot(monaco.Uri.parse(proposal.file).fsPath, root);
  await openFile(root, path, groupId, client, lsp);

  const document = useTabsStore.getState().documents[path];
  if (!document || useTabsStore.getState().epoch !== epoch ||
      document.model.uri.toString() !== proposal.file ||
      proposal['base-revision'] !== revision(document.model.getValue())) {
    return false;
  }

  const operations: monaco.editor.IIdentifiedSingleEditOperation[] = proposal.edits.map((edit) => ({
    range: monaco.Range.lift(fromLspRange(edit.range)),
    text: edit['new-text'],
  }));
  document.model.pushStackElement();
  document.model.pushEditOperations(null, operations, () => null);
  document.model.pushStackElement();
  return true;
}
