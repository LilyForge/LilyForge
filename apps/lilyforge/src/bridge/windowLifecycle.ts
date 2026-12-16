// SPDX-License-Identifier: GPL-3.0-or-later

/** Native window-lifecycle adapter. Tauri imports stay inside `src/bridge/`, preserving the
 * frontend boundary enforced by `eslint.config.js`; callers provide the persistence policy. */

import { invoke, isTauri } from '@tauri-apps/api/core';
import type { UnlistenFn } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';

export interface NativeCloseRequest {
  preventDefault: () => void;
}

function noop(): void {
  // Browser/unit-test environments do not install a native listener.
}

/** Subscribe to native close requests. Browser/unit-test environments receive a no-op disposer. */
export async function onNativeCloseRequested(
  handler: (event: NativeCloseRequest) => void | Promise<void>,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return noop;
  }
  return getCurrentWindow().onCloseRequested(handler);
}

/** Ask the window to close, the same ordinary, cancelable way a user clicking the native close
 * control would: {@link onNativeCloseRequested}'s listener (`app.tsx`) intercepts this exactly
 * once and runs its own flush/save/mark-clean-shutdown sequence before actually closing. Callers
 * that already know the window must close — a user choosing **Start in Safe Mode**
 * (`recovery/RecoveryCenter.tsx`), say — use this to *start* that sequence; nothing here repeats
 * or bypasses it. Do not call this a second time to try to force a close that is already under
 * way — that is exactly the unreliable pattern {@link finishShutdown} replaces. */
export async function requestNativeClose(): Promise<void> {
  await getCurrentWindow().close();
}

/** Destroy the window immediately once the caller has completed its durable shutdown barrier
 * (flush, save session, mark the clean shutdown). Calls the dedicated `finish_shutdown` command
 * rather than reissuing an ordinary `close()`: a real build showed a second `close()` is not
 * reliable here — it re-enters the same cancelable close-request round trip
 * {@link onNativeCloseRequested}'s listener already intercepted once, and can leave the window
 * open indefinitely even after the flush itself durably succeeded. `finish_shutdown` calls
 * Tauri's non-cancelable `Window::destroy` directly, so once this is called the window (and, via
 * `main.rs`'s `on_window_event`, the process) reliably goes away. A no-op in a browser/unit-test
 * environment. */
export async function finishShutdown(): Promise<void> {
  if (!isTauri()) {
    return;
  }
  await invoke('finish_shutdown');
}

/** Spawn a fresh instance of this same application with `--safe-mode` (crash recovery
 *  The "Start in Safe Mode" route). Does not affect
 * this process: the caller still performs its own ordinary clean-shutdown-and-close sequence
 * afterwards, exactly as a normal quit does. A no-op in a browser/unit-test environment, where
 * there is no packaged executable to relaunch. */
export async function relaunchInSafeMode(): Promise<void> {
  if (!isTauri()) {
    return;
  }
  await invoke('relaunch_in_safe_mode');
}
