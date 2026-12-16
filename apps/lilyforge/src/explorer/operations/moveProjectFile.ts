// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Move one project file, and bring everything that pointed at it along.
 *
 * # What was missing
 *
 * `project/move-file` has been a live backend capability since the editor, and
 * `explorer/operations/fileOps.ts` has had a wrapper for it since then that **nothing ever
 * called** — there was no drag-and-drop, no menu item, and no command. The capability existed and
 * the route to it did not.
 *
 * # Why this is more than one bridge call
 *
 * The acceptance is that "open tabs, include diagnostics, source maps and session paths all follow
 * it in one coordinated operation" — not that the file lands in the right place and the rest is
 * repaired afterwards. Concretely, in order:
 *
 * 1. **Save first if the buffer is dirty.** A move renames the file on disk; an unsaved buffer
 *    still pointing at the old path would be edits with nowhere to go. Saving is the only
 *    behaviour that does not lose them.
 * 2. **Move.**
 * 3. **Retarget every group that had it open.** A Monaco model is keyed by URI, so the moved file
 *    is a *new* model: the new path is opened in the same group and the old tab closed, in that
 *    order, so the group is never briefly empty and the editor never flickers to another file.
 * 4. **Drop the old path's diagnostics.** `lilyls` never publishes an "all clear" for a document
 *    it no longer has open, so a stale marker would otherwise sit in Problems pointing at a file
 *    that is not there.
 *
 * The include graph, the source maps and the session's own recorded paths all follow from the
 * backend's file watcher, which observes the same rename and republishes — one update path, not a
 * second one this module would have to keep in agreement with it.
 *
 * # Failure
 *
 * A failed move leaves everything alone: the save has already happened (which is not a loss), the
 * tabs are untouched, and the error is reported. If reopening after a successful move fails,
 * the original buffer stays open and a notification names both paths.
 */

import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';
import { documentUri, openFile, saveFile } from '../../editor/sync/fileSync.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { log } from '../../log.js';
import { useDiagnosticsStore } from '../../stores/diagnosticsStore.js';
import { useNotificationsStore } from '../../stores/notificationsStore.js';
import { moveFile } from './fileOps.js';

export interface MoveContext {
  client: BridgeClient;
  lsp: LspClient;
  /** The open project's root, for resolving the moved file's editor URI. */
  root: string;
}

/**
 * Move `from` to `to`, coordinating the editor state that pointed at it.
 *
 * Both paths use the project-relative spelling used by the tab store.
 *
 * @returns `true` when the file moved, `false` when it did not — reported to the user either way.
 */
export async function moveProjectFile(
  context: MoveContext,
  from: string,
  to: string,
): Promise<boolean> {
  if (from === to) {
    return false;
  }

  const tabs = useTabsStore.getState();
  const epoch = tabs.epoch;
  const sources = Object.keys(tabs.documents).filter((path) => path === from || path.startsWith(`${from}/`));
  const destinations = sources.map((path) => `${to}${path.slice(from.length)}`);
  if (destinations.some((path) => tabs.documents[path])) {
    report(`Could not move ${from}`, new Error('A destination is already open. Close it before moving.'));
    return false;
  }
  try {
    for (const path of sources) {
      if (useTabsStore.getState().isDirty(path)) await saveFile(path, context.client);
    }
    if (useTabsStore.getState().epoch !== epoch) return false;
    await moveFile(context.client, from, to);
  } catch (error: unknown) {
    report(`Could not move ${from}`, error);
    return false;
  }
  if (useTabsStore.getState().epoch !== epoch) return true;

  for (const path of sources) {
    const destination = `${to}${path.slice(from.length)}`;
    const groups = useTabsStore.getState().groups.filter((group) => group.tabs.includes(path));
    for (const group of groups) {
      try {
        await openFile(context.root, destination, group.id, context.client, context.lsp);
        if (useTabsStore.getState().epoch !== epoch) return true;
        const current = useTabsStore.getState();
        const source = current.documents[path];
        const target = current.documents[destination];
        if (!target) throw new Error('The moved file could not be reopened');
        // Edits typed during save/move/read remain in the new buffer as unsaved edits.
        if (source && source.model.getValue() !== target.model.getValue()) {
          target.model.pushEditOperations([], [{ range: target.model.getFullModelRange(), text: source.model.getValue() }], () => null);
        }
        current.closeTab(group.id, path);
      } catch (error: unknown) {
        report(`Moved ${path} but could not reopen it at ${destination}; the original buffer is still open`, error);
      }
    }
    useDiagnosticsStore.getState().setForUri(documentUri(context.root, path).toString(), []);
  }
  return true;
}

function report(title: string, error: unknown): void {
  log.error('explorer', title, error);
  useNotificationsStore.getState().push({
    level: 'error',
    title,
    message: error instanceof Error ? error.message : String(error),
  });
}
