// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Where the user has been, and how to go back there.
 *
 * # One history, three kinds of place
 *
 * The design asks for "recent locations and back/forward navigation across files, **preview and grob
 * jumps**" — one history, not one per panel. So a location is a tagged union rather than a file
 * path: a position in a source file, a page in the preview, a grob in the Inspector. Each variant
 * carries exactly what replaying that jump needs, which is why `preview` keeps its scroll fraction
 * and `grob` keeps the build it belongs to: a history entry that cannot be replayed is a label,
 * not a destination.
 *
 * # Why the store performs the jump
 *
 * `goTo` lives here rather than in the components because back and forward have to *not* record
 * what they replay — otherwise pressing Back twice walks between the same two entries forever.
 * That suppression is one flag around one call, and it only stays correct if every replay goes
 * through the same function. A component that wants to navigate calls {@link goToLocation}; it
 * does not open a file itself and then tell this store about it afterwards.
 *
 * # What records, and what does not
 *
 * `editor/sync/fileSync.ts`'s two open helpers record, so every existing route into a file — the
 * Problems panel, a build log link, point-and-click from the preview, Quick Open, Go to Symbol,
 * the outline, the include tree — lands in the history without each of them remembering to.
 * Activating an already-open tab does not: switching tabs is not a jump, and recording it would
 * bury the actual jumps under it.
 */

import { create } from 'zustand';
import type { grobInspect } from '@lilyforge/lilybridge-client';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { grobIdKey } from '../grob/grobId.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { log } from '../log.js';
import { useProjectStore } from '../stores/projectStore.js';

/** A 0-based LSP position, the convention every navigation surface in this application already
 * resolves to before reaching `openFileAtPosition`. */
export interface NavigationPosition {
  line: number;
  character: number;
}

export type NavigationLocation =
  | {
      kind: 'file';
      /** Absolute, as every `project/*-file` method and the tabs store both use. */
      path: string;
      position?: NavigationPosition;
      label: string;
    }
  | {
      kind: 'preview';
      /** The `BuildTargetId::key` whose preview this page belongs to. */
      target: string;
      page: number;
      fraction: number;
      label: string;
    }
  | {
      kind: 'grob';
      /** The build the grob belongs to; a grob id means nothing without it. */
      build: string;
      grob: grobInspect.GrobIdDto;
      label: string;
    };

/** How many places back the history goes. Beyond this the oldest entries are dropped: a history
 * long enough to page through is a search surface, and Quick Open is already that. */
const HISTORY_LIMIT = 50;

/** A value equal for two entries that name the same place, so that arriving somewhere the user
 * already is does not grow the history. Line-granular for files: moving the caret within a line
 * is not a jump. */
export function locationKey(location: NavigationLocation): string {
  switch (location.kind) {
    case 'file':
      return `file:${location.path}:${String(location.position?.line ?? '')}`;
    case 'preview':
      return `preview:${location.target}:${String(location.page)}`;
    case 'grob':
      return `grob:${location.build}:${grobIdKey(location.grob)}`;
  }
}

export interface NavigationStore {
  /** Oldest first. */
  history: NavigationLocation[];
  /** Index of the entry the user is currently at, or `-1` when the history is empty. */
  index: number;
  /** True while a back/forward replay is in flight — see this module's own doc. */
  replaying: boolean;
  record: (location: NavigationLocation) => void;
  /** Move one entry back and replay it. A no-op at the start of the history. */
  back: () => Promise<void>;
  forward: () => Promise<void>;
  /** Jump to `location` and record it, the one route every navigation surface uses. */
  goTo: (location: NavigationLocation) => Promise<void>;
  /** Distinct places, most recent first — what a "Recent Locations" list shows. */
  recent: () => NavigationLocation[];
  /** Forget everything. Called when the open project changes: every path in the history named a
   * file in the project that is no longer open. */
  clear: () => void;
}

export const useNavigationStore = create<NavigationStore>((set, get) => ({
  history: [],
  index: -1,
  replaying: false,

  record: (location) => {
    const { history, index, replaying } = get();
    if (replaying) {
      return;
    }
    if (index >= 0 && history[index] && locationKey(history[index]) === locationKey(location)) {
      // Already here. Replace rather than push, so the entry carries the newer position (a
      // different column on the same line) without becoming a second stop on the way back.
      const next = [...history];
      next[index] = location;
      set({ history: next });
      return;
    }
    // Everything after the current entry is a future the user just abandoned by going somewhere
    // else — the same rule a browser's own history follows, and the reason Forward greys out.
    const kept = history.slice(0, index + 1);
    const grown = [...kept, location];
    const overflow = Math.max(0, grown.length - HISTORY_LIMIT);
    set({ history: grown.slice(overflow), index: grown.length - overflow - 1 });
  },

  back: async () => {
    const { history, index } = get();
    if (index <= 0) {
      return;
    }
    const target = history[index - 1];
    if (!target) {
      return;
    }
    set({ index: index - 1 });
    await replay(target, set);
  },

  forward: async () => {
    const { history, index } = get();
    if (index < 0 || index >= history.length - 1) {
      return;
    }
    const target = history[index + 1];
    if (!target) {
      return;
    }
    set({ index: index + 1 });
    await replay(target, set);
  },

  goTo: async (location) => {
    get().record(location);
    await performJump(location);
  },

  recent: () => {
    const seen = new Set<string>();
    const out: NavigationLocation[] = [];
    for (let i = get().history.length - 1; i >= 0; i -= 1) {
      const location = get().history[i];
      if (!location) {
        continue;
      }
      const key = locationKey(location);
      if (seen.has(key)) {
        continue;
      }
      seen.add(key);
      out.push(location);
    }
    return out;
  },

  clear: () => {
    set({ history: [], index: -1, replaying: false });
  },
}));

/** Replay `target` without recording it. The flag is cleared in a `finally` so a failed jump — a
 * file deleted since it was visited, say — does not leave the store permanently unable to record
 * anything again. */
async function replay(
  target: NavigationLocation,
  set: (partial: Partial<NavigationStore>) => void,
): Promise<void> {
  set({ replaying: true });
  try {
    await performJump(target);
  } finally {
    set({ replaying: false });
  }
}

async function performJump(location: NavigationLocation): Promise<void> {
  try {
    switch (location.kind) {
      case 'file':
        await jumpToFile(location.path, location.position);
        break;
      case 'preview':
        // Imported lazily: `preview/` pulls in the SVG page renderer, and the navigation history
        // must not make every consumer of this store depend on that.
        await (await import('./jumps.js')).jumpToPreviewPage(location.target, location.page, location.fraction);
        break;
      case 'grob':
        await (await import('./jumps.js')).jumpToGrob(location.build, location.grob);
        break;
    }
  } catch (error: unknown) {
    // A place that no longer exists is an ordinary outcome of navigating history, not a failure
    // worth a toast: the file was deleted, the build was evicted. Logged, and the history keeps
    // its entry so Forward still works.
    log.warn('navigation', 'could not navigate to a recorded location', error);
  }
}

async function jumpToFile(path: string, position?: NavigationPosition): Promise<void> {
  const client = getCurrentBridgeClient();
  const lsp = getCurrentLspClient();
  const root = useProjectStore.getState().project?.root;
  if (!client || !lsp || !root) {
    return;
  }
  const groupId = useTabsStore.getState().activeGroupId;
  const { openFile, openFileAtPosition } = await import('../editor/sync/fileSync.js');
  if (position) {
    await openFileAtPosition(root, path, position, groupId, client, lsp);
  } else {
    await openFile(root, path, groupId, client, lsp);
  }
}

/** Record a place the user has arrived at, from outside React. The one function
 * `editor/sync/fileSync.ts` and the preview/grob reveal helpers call. */
export function recordLocation(location: NavigationLocation): void {
  useNavigationStore.getState().record(location);
}

/** Jump to `location`, recording it. The one route every navigation surface uses. */
export function goToLocation(location: NavigationLocation): Promise<void> {
  return useNavigationStore.getState().goTo(location);
}
