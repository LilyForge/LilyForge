// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Groups `WorkspaceSearchMatch[]` by file into the
 * virtualised `Tree` primitive's own `TreeNode[]` shape — presentation only, matching
 * `metadata-explorer/metadataTree.ts`'s established pattern for turning a flat bridge/`ls` result
 * into a tree the sidebar-style panels already use.
 */

import type { WorkspaceSearchMatch } from '../editor/lsp/LspClient.js';
import type { TreeNode } from '../design-system/primitives/index.js';

/** The file name portion of a `file://` URI, for a readable group label — the full URI stays
 * available as the node's own `id`, so nothing here is a lossy identifier. */
function fileName(uri: string): string {
  const decoded = decodeURIComponent(uri);
  const slash = decoded.lastIndexOf('/');
  return slash === -1 ? decoded : decoded.slice(slash + 1);
}

/** One file group per distinct `uri`, in the order matches were first seen — never re-sorted,
 * since `ls/workspace-search` already visits files in its own deterministic order. */
export function buildResultsTree(matches: readonly WorkspaceSearchMatch[]): TreeNode[] {
  const groups = new Map<string, WorkspaceSearchMatch[]>();
  for (const match of matches) {
    const group = groups.get(match.uri) ?? [];
    group.push(match);
    groups.set(match.uri, group);
  }

  return Array.from(groups, ([uri, group]) => ({
    id: uri,
    label: `${fileName(uri)} (${String(group.length)})`,
    children: group.map((match, index) => ({
      id: `${uri}#${String(index)}`,
      label: `${String(match.range.start.line + 1)}:${String(match.range.start.character + 1)}  ${match.lineText.trim()}`,
    })),
  }));
}
