// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The currently active editor tab's `file://` URI: the `trace` domain's `source` parameter is "the file to build the static half of
 * the analysis from — ordinarily whichever file is focused in the editor"
 * (`crates/lilybridge/src/dto/trace.rs::ProvenanceParamsDto::source`'s own doc), so this reads
 * exactly that: `stores/projectStore.ts`'s root, joined with `editor/tabs/tabsStore.ts`'s active
 * group's active tab, through `fileSync.ts::documentUri` — never a second URI-building
 * implementation.
 */

import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../tabs/tabsStore.js';
import { documentUri } from './fileSync.js';

/** `undefined` when no project is open or no tab is active in the active group — the ordinary
 * "nothing to explain against yet" case, never a placeholder URI. */
export function useActiveSourceUri(): string | undefined {
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const activeTab = useTabsStore(
    (store) => store.groups.find((group) => group.id === activeGroupId)?.activeTab,
  );
  if (!root || !activeTab) {
    return undefined;
  }
  return documentUri(root, activeTab).toString();
}
