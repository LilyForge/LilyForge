// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * **What am I building, and what am I looking at?** — the active build target.
 *
 * # Why a store rather than component state
 *
 * Four surfaces need the same answer at once: the Build Manager builds it, the Preview shows it,
 * the status bar names it, and the Artifact Manager filters by it. Before it there was
 * no answer at all — only the project's default entry point could be built, the
 * entry-point names that reached the frontend were never displayed, and the
 * preview showed whichever build finished most recently regardless of which target it belonged to.
 *
 * # Every field here is a bridge-DTO value
 *
 * Which targets exist, which profiles a project offers, whether a target can be built and why not
 * are all decided in `lilyproject::target` against the resolved project. This store holds the
 * answers; no selector below re-derives one. That is the same convention every other store in this
 * application keeps, and it is what stops `PROFILE_OPTIONS` — a four-element array literal in the
 * Build Manager that made a manifest's own profiles unreachable — from being reinvented.
 */

import { create } from 'zustand';
import type {
  projectFileChanged,
  targetList,
  targetResolveResult,
} from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';

export interface TargetStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  /** One target per entry point, under the project's default profile. */
  targets: targetList.BuildTargetDto[];
  /** Every profile this project offers: the built-in ones plus the manifest's own. */
  profiles: string[];
  /** The profile preselected when nothing else says. */
  defaultProfile: string;
  /** The project's default target id, or `null` for a project with no entry point — a library of
   * `.ily` files, which is a normal state and not an error. */
  defaultTargetId: string | null;
  /** The target the user has selected. `null` until a project is loaded. */
  activeTargetId: string | null;
  /**
   * The target the Preview is pinned to, when the user has pinned one.
   *
   * `null` means "follow the active target", which is what most people want most of the time.
   * Pinning is for the case the design names explicitly: looking at the full score while building a part,
   * without the part's build replacing what is on screen merely because it finished later.
   */
  pinnedTargetId: string | null;
  error: BridgeRequestError | null;

  load: (client: BridgeClient) => Promise<void>;
  setActiveTarget: (id: string | null) => void;
  setPinnedTarget: (id: string | null) => void;
  /** Change the profile of the active target, keeping its entry point. */
  setProfile: (client: BridgeClient, profile: string) => Promise<void>;
  /** Clear everything — a project switch or close. */
  reset: () => void;
}

/** The target the Preview should show: the pinned one when there is one, else the active one. */
export function previewTargetId(store: TargetStore): string | null {
  return store.pinnedTargetId ?? store.activeTargetId;
}

/** The target with this id, when it is one this project offers. */
export function findTarget(
  store: Pick<TargetStore, 'targets'>,
  id: string | null,
): targetList.BuildTargetDto | undefined {
  return id === null ? undefined : store.targets.find((target) => target.id === id);
}

/** A target's id split back into the entry point and profile it names. */
export function decomposeTargetId(id: string): { entry: string; profile: string } | undefined {
  const separator = id.lastIndexOf('::');
  if (separator <= 0 || separator + 2 >= id.length) {
    return undefined;
  }
  return { entry: id.slice(0, separator), profile: id.slice(separator + 2) };
}

const EMPTY = {
  targets: [] as targetList.BuildTargetDto[],
  profiles: [] as string[],
  defaultProfile: 'default',
  defaultTargetId: null,
  activeTargetId: null,
  pinnedTargetId: null,
} as const;

export const useTargetStore = create<TargetStore>((set, get) => ({
  status: 'idle',
  ...EMPTY,
  error: null,

  load: async (client) => {
    set({ status: get().status === 'idle' ? 'loading' : get().status, error: null });
    try {
      const result = await client.request<undefined, targetList.TargetListDto>(
        'target/list',
        undefined,
      );
      const previous = get().activeTargetId;
      // Keep the user's selection across a reload when it still names something — a rescan after a
      // save must not move the preview off what they were looking at. Fall back to the project's
      // default only when it genuinely no longer exists.
      const stillThere = result.targets.some((target) => target.id === previous);
      set({
        status: 'loaded',
        targets: result.targets,
        profiles: result.profiles,
        defaultProfile: result['default-profile'],
        defaultTargetId: result['default-target'] ?? null,
        activeTargetId: stillThere ? previous : result['default-target'] ?? null,
        pinnedTargetId: result.targets.some((target) => target.id === get().pinnedTargetId)
          ? get().pinnedTargetId
          : null,
      });
    } catch (error) {
      set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
    }
  },

  setActiveTarget: (id) => { set({ activeTargetId: id }); },

  setPinnedTarget: (id) => { set({ pinnedTargetId: id }); },

  setProfile: async (client, profile) => {
    const active = get().activeTargetId;
    const decomposed = active === null ? undefined : decomposeTargetId(active);
    if (!decomposed) {
      return;
    }
    try {
      // Resolved on the backend rather than assembled here: whether that entry point under that
      // profile is a target at all — and whether it is *available* — is `lilyproject::target`'s
      // answer, and a string this store concatenated would be a guess at one.
      const result = await client.request<
        { entry: string; profile: string },
        targetResolveResult.ResolveTargetResultDto
      >('target/resolve', { entry: decomposed.entry, profile });
      if (result.target) {
        set({ activeTargetId: result.target.id });
      }
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
    }
  },

  reset: () => { set({ status: 'idle', ...EMPTY, error: null }); },
}));

/** How long a burst of file events settles before the target list is asked for again. */
const TARGET_RELOAD_DELAY_MS = 150;

/** Whether a changed path can alter which entry points the project has: a LilyPond source, or the
 * manifest that declares them. */
function affectsTargets(path: string): boolean {
  return /\.i?ly$/i.test(path) || /(^|[\\/])lilyforge\.toml$/i.test(path);
}

/**
 * Keep the target list in step with the project on disk.
 *
 * The list is loaded when a project opens, so a `.ly` file that appears afterwards — the first
 * score of a folder that was opened empty — would otherwise leave the status bar, the preview and
 * the Artifact Manager describing no target until the project was reopened. The backend refreshes
 * its own entry points before it publishes `project/file-changed`, so asking again here sees the
 * new file. {@link TargetStore.load} keeps the user's selection when it still exists.
 *
 * @returns The function that stops listening.
 */
export function watchTargetsForFileChanges(client: BridgeClient): () => void {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const unsubscribe = client.onEvent((event) => {
    if (event.topic !== 'project/file-changed') {
      return;
    }
    const payload = event.payload as projectFileChanged.FileChangeEventDto;
    const paths = [...payload.changed.map((file) => file.path), ...payload.removed];
    if (!paths.some(affectsTargets)) {
      return;
    }
    clearTimeout(timer);
    timer = setTimeout(() => {
      void useTargetStore.getState().load(client);
    }, TARGET_RELOAD_DELAY_MS);
  });
  return () => {
    clearTimeout(timer);
    unsubscribe();
  };
}
