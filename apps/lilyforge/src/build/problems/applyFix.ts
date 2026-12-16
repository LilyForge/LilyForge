// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Applies a `SuggestedFixDto` from the Problems panel (the inline quick fix) through the exact
 * same primitive Monaco's own lightbulb ultimately uses to apply a code action's edits —
 * `model.pushEditOperations` — the same one `editor/tabs/EditorGroup.tsx`'s format-on-save
 * already calls. Not a second "apply this fix" implementation: `SuggestedFixDto.edits` already
 * carries the finished edits (`crates/lilybridge/src/dto/diagnostic.rs`), so there is no server
 * round trip to duplicate either — this only opens whichever file(s) the edits target and pushes
 * them, exactly what accepting Monaco's own lightbulb suggestion does.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type { diagnostic } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';
import { fromLspRange } from '../../editor/lsp/positions.js';
import { openFile } from '../../editor/sync/fileSync.js';
import { relativeToRoot } from '../output/logLines.js';

export async function applyFix(
  fix: diagnostic.SuggestedFixDto,
  root: string,
  groupId: string,
  client: BridgeClient,
  lsp: LspClient,
): Promise<void> {
  const byUri = new Map<string, diagnostic.FileEditDto[]>();
  for (const edit of fix.edits) {
    const list = byUri.get(edit.uri) ?? [];
    list.push(edit);
    byUri.set(edit.uri, list);
  }

  for (const [uri, edits] of byUri) {
    const parsed = monaco.Uri.parse(uri);
    const path = relativeToRoot(parsed.fsPath, root);
    await openFile(root, path, groupId, client, lsp);
    const model = monaco.editor.getModel(parsed);
    if (!model) {
      continue;
    }
    model.pushEditOperations(
      [],
      edits.map((edit) => ({ range: fromLspRange(edit.range), text: edit['new-text'] })),
      () => null,
    );
  }
}
