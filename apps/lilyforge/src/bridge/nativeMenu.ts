// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one place outside `client.ts`'s own bridge-protocol event stream allowed to subscribe to a
 * raw Tauri event directly (`docs/CONVENTIONS.md` §2, mechanised by `eslint.config.js`'s
 * `no-restricted-imports` on `@tauri-apps/api/event`) — the native "File" menu
 * (`src-tauri/src/main.rs::build_menu`) is Tauri UI chrome, not a `lilybridge` domain event, so it
 * has no DTO and never will; wrapping the raw `listen()` call here, behind a plain
 * subscribe/unsubscribe function, is what keeps every other module honouring that rule while still
 * being reachable (`commands/nativeMenuBridge.ts`, the one caller).
 */

import { listen } from '@tauri-apps/api/event';

const MENU_COMMAND_EVENT = 'lilyforge://menu-command';

/** Subscribes `handler` to native File-menu clicks, called with the clicked item's id (chosen in
 * `build_menu` to equal an existing `commands/registry` command id). Returns an unsubscribe
 * function; safe to call even if the underlying Tauri `listen()` promise has not yet resolved. */
export function listenForMenuCommands(handler: (commandId: string) => void): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;
  listen<string>(MENU_COMMAND_EVENT, (event) => { handler(event.payload); })
    .then((stop) => {
      if (cancelled) {
        stop();
      } else {
        unlisten = stop;
      }
    })
    .catch(() => {
      // No native menu to listen to (a plain-browser `npm run dev` session, say) — nothing to
      // subscribe to, and nothing further to do here.
    });
  return () => {
    cancelled = true;
    unlisten?.();
  };
}
