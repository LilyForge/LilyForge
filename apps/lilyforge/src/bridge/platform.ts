// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one module permitted to invoke this application's own **native platform commands**
 * — matching `client.ts`'s "one module calls into Tauri" convention for the
 * IPC dispatch/event channel and `dialog.ts`'s for the file dialogs (`docs/CONVENTIONS.md` §2),
 * applied to the three native commands.
 *
 * # What crosses this boundary
 *
 * A `PlatformTarget` — an artifact handle, a project-relative path, the output directory or the
 * project root — and nothing else. **Never an absolute path.** The backend resolves the target
 * against state it already owns (`lilybridge::domain::platform::resolve`) and refuses anything
 * outside the open project and this session's artifact store, which is what allows the capability
 * grants in `src-tauri/capabilities/default.json` to be as narrow as they are.
 *
 * # Why not through the bridge dispatcher
 *
 * These are operating-system calls — showing a file in Finder, handing it to the default
 * application — so they belong to the application's own Tauri command layer, where the grant is
 * declared and auditable. Everything that is *not* an OS call goes through the dispatcher like
 * every other domain operation; `platform/export`, a plain file copy, does.
 */

import { invoke } from '@tauri-apps/api/core';

/** What a native action acts on. Mirrors `lilybridge::dto::platform::PlatformTargetDto`. */
export type PlatformTarget =
  | { kind: 'artifact'; id: string }
  | { kind: 'project-file'; path: string }
  | { kind: 'output-dir' }
  | { kind: 'project-root' };

/** Which native actions this build granted itself, as the application reports them. */
export interface NativeCapabilities {
  reveal: boolean;
  'open-external': boolean;
  export: boolean;
  print: boolean;
}

/** Show `target` in the platform's file manager. */
export function revealPath(target: PlatformTarget): Promise<void> {
  return invoke('reveal_path', { target });
}

/** Hand `target` to the operating system's default application for its type. */
export function openExternal(target: PlatformTarget): Promise<void> {
  return invoke('open_external', { target });
}

/**
 * Which of these this build can perform.
 *
 * Asked of the application rather than of the bridge because the grants are the application's. A
 * process with no native side — the WebSocket server, a test harness — rejects this call, and the
 * caller treats that as "nothing granted", which is exactly true for it.
 */
export function nativeCapabilities(): Promise<NativeCapabilities> {
  return invoke('platform_capabilities');
}
