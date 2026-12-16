// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The application's own system commands (`src-tauri/src/system.rs`): how this build identifies
 * itself, and saving a finished diagnostic report where the user picks in a native dialog. The
 * path is chosen natively and never passes through the webview.
 */

import { invoke } from '@tauri-apps/api/core';

export interface SystemInfo {
  version: string;
  commit: string | null;
  source: 'clean' | 'dirty' | 'unknown';
  profile: string;
  target: string;
  os: string;
  arch: string;
  webview: string | null;
}

export function systemInfo(): Promise<SystemInfo> {
  return invoke('system_info');
}

/** Save `text` where the user chooses; resolves to the file name, or `null` if they cancelled. */
export function saveDiagnosticReport(text: string): Promise<string | null> {
  return invoke('save_diagnostic_report', { text });
}
