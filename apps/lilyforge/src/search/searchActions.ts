// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The workspace search/replace panel's own bridge/`ls`
 * requests — thin projections, matching every other feature's `*Actions.ts` file. Search goes
 * through `ls/workspace-search` (`LspClient.workspaceSearch`, `lilyls::search`'s own new logic);
 * apply/undo go through the `project` domain's `project/replace-in-files`/`project/undo-replace`
 * (disk-facing, like `project/save-file`), since a replaced file need not be open as an editor tab.
 */

import type {
  projectReplaceInFiles,
  projectReplaceInFilesResult,
  projectUndoReplaceResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import type { WorkspaceSearchMatch, WorkspaceSearchParams, WorkspaceSearchResult } from '../editor/lsp/LspClient.js';
import i18next from '../i18n/index.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import type { CancellationToken } from 'vscode-jsonrpc/browser';

/** `ls/workspace-search`. */
export async function searchWorkspace(
  lsp: LspClient,
  query: string,
  options: { isRegex: boolean; caseSensitive: boolean },
  token?: CancellationToken,
): Promise<WorkspaceSearchResult> {
  const params: WorkspaceSearchParams = {
    query,
    isRegex: options.isRegex,
    caseSensitive: options.caseSensitive,
  };
  return lsp.workspaceSearch(params, token);
}

/** Groups `matches` by file and replaces each one's own matched range with `replacement` —
 * `project/replace-in-files`'s own per-file `FileEditDto.edits`, one atomic call across every
 * file at once. Throws a `BridgeRequestError` on refusal (an out-of-range edit, an unreadable
 * file) — the whole call is all-or-nothing, per that method's own doc. */
export async function replaceMatches(
  client: BridgeClient,
  matches: readonly WorkspaceSearchMatch[],
  replacement: string,
): Promise<string[]> {
  for (const document of Object.values(useTabsStore.getState().documents)) {
    if (matches.some((match) => match.uri === document.model.uri.toString()) &&
        useTabsStore.getState().isDirty(document.path)) {
      throw new Error(i18next.t('search.saveBeforeReplace'));
    }
  }
  const bases = new Map<string, string>();
  const byUri = new Map<string, projectReplaceInFiles.WorkspaceTextEditDto[]>();
  for (const match of matches) {
    if (!match.revision || (bases.has(match.uri) && bases.get(match.uri) !== match.revision)) {
      throw new Error(i18next.t('search.staleResults'));
    }
    bases.set(match.uri, match.revision);
    const edits = byUri.get(match.uri) ?? [];
    edits.push({ range: match.range, 'new-text': replacement });
    byUri.set(match.uri, edits);
  }
  const edits: projectReplaceInFiles.FileEditDto[] = Array.from(byUri, ([uri, fileEdits]) => ({
    uri,
    'base-revision': bases.get(uri),
    edits: fileEdits,
  }));

  const result = await client.request<
    projectReplaceInFiles.ReplaceInFilesParamsDto,
    projectReplaceInFilesResult.ReplaceInFilesResultDto
  >('project/replace-in-files', { edits });
  return result['files-changed'];
}

/** `project/undo-replace` — restores the one most recent `replaceMatches` call this session made.
 * Empty when there was nothing pending (already undone, or nothing replaced yet). */
export async function undoReplace(client: BridgeClient): Promise<string[]> {
  const result = await client.request<undefined, projectUndoReplaceResult.UndoReplaceResultDto>(
    'project/undo-replace',
    undefined,
  );
  return result['files-restored'];
}
