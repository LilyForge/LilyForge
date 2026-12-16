// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one module that calls the application's updater commands (`src-tauri/src/updater.rs`).
 *
 * Nothing here runs on its own: every call is the user's, or the start-up check the
 * `updates.check-on-startup` setting turns on. Signature verification happens natively before
 * anything is installed; this module never sees a package.
 */

import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';

export type UpdateChannel = 'stable' | 'beta';

/** A newer version, as offered before anything is downloaded. */
export interface UpdateOffer {
  currentVersion: string;
  version: string;
  channel: UpdateChannel;
  notes: string | null;
  date: string | null;
}

/** Download progress, in bytes. */
export interface UpdateProgress {
  downloaded: number;
  total: number | null;
  /** The download is complete and the package is being verified and installed. */
  installing: boolean;
}

const UPDATE_PROGRESS_EVENT = 'lilyforge://update-progress';

/** Ask `channel` for a newer version; `null` when this one is current. */
export function checkForUpdate(channel: UpdateChannel): Promise<UpdateOffer | null> {
  return invoke('check_for_update', { channel });
}

/** Download, verify and install `version`, which must be the one the last check offered. */
export function installUpdate(version: string): Promise<void> {
  return invoke('install_update', { version });
}

/** Abandon a running download. */
export function cancelUpdate(): Promise<void> {
  return invoke('cancel_update');
}

/** Receive download progress until the returned function is called. */
export function listenForUpdateProgress(
  onProgress: (progress: UpdateProgress) => void,
): Promise<UnlistenFn> {
  return listen<UpdateProgress>(UPDATE_PROGRESS_EVENT, (event) => {
    onProgress(event.payload);
  });
}
