// SPDX-License-Identifier: GPL-3.0-or-later

/** Create/rename/delete/move — each a direct call to the
 * matching `project/*-file` bridge method, never a direct filesystem call from the frontend. The
 * Project Explorer's own tree does not update itself from these calls' results: the backend's
 * file watcher observes the same change and publishes `project/file-changed`, which
 * `ProjectExplorer.tsx` already listens to — one update path, not two that could disagree. */

import type { BridgeClient } from '../../bridge/client.js';

export function createFile(client: BridgeClient, path: string, directory: boolean): Promise<unknown> {
  return client.request('project/create-file', { path, directory });
}

export function deleteFile(client: BridgeClient, path: string): Promise<unknown> {
  return client.request('project/delete-file', { path });
}

export function renameFile(client: BridgeClient, from: string, to: string): Promise<unknown> {
  return client.request('project/rename-file', { from, to });
}

export function moveFile(client: BridgeClient, from: string, to: string): Promise<unknown> {
  return client.request('project/move-file', { from, to });
}
