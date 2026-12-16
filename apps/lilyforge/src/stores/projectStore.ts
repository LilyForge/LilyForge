// SPDX-License-Identifier: GPL-3.0-or-later

import { create } from 'zustand';
import type { projectSession, projectOpenResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { beginPerformanceMeasurement } from '../performance.js';

let projectGeneration = 0;
let cancelProjectRequest: (() => void) | undefined;

function beginProjectRequest(): { generation: number; finish: () => void } {
  cancelProjectRequest?.();
  const generation = ++projectGeneration;
  return {
    generation,
    finish: () => {
      if (generation === projectGeneration) {
        cancelProjectRequest = undefined;
      }
    },
  };
}

/**
 * The currently open project (if any) and its persisted panel layout. Holds exactly the shapes
 * `project/restore-session` and `project/open` return — no field here is computed from another; a
 * store derives nothing `lilybridge` did not already decide.
 *
 * Conformance fix for the shell's `ProjectStore.load(root)`: `restoreSession`
 * alone only ever restored the one project the backend last recorded — `openProject`/
 * `closeProject` are the general lifecycle. Every method here still only
 * sequences existing bridge calls and stores exactly what comes back — no domain decision is made
 * in this file.
 */
export interface ProjectStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  project: projectSession.ProjectSummaryDto | null;
  layout: unknown;
  error: BridgeRequestError | null;
  /** Set by {@link ProjectStore.openProject} when the user picked a standalone `.ly` file rather
   * than a directory (`OpenProjectResultDto.active-file`) — the path, relative to `project.root`,
   * `EditorAreaPanel` should open as the initial tab instead of the project's default entry point.
   * Consumed and cleared by {@link ProjectStore.consumePendingActiveFile}; presentation sequencing
   * only, not a decision — the backend already decided which file this is. */
  pendingActiveFile: string | null;
  restoreSession: (client: BridgeClient) => Promise<void>;
  /** Opens `path` (a project directory or a standalone `.ly` file) as the current project,
   * replacing whatever was open before. Throws a {@link BridgeRequestError} the caller is expected
   * to handle (surfaced as a notification, per this app's own error-boundary convention) rather
   * than swallowing it the way `restoreSession` swallows a stale recorded project — the caller just
   * picked this path, so a failure here is real, actionable information for them. Callers are
   * responsible for confirming unsaved changes and clearing per-project UI state first
   * (`project/projectLifecycle.ts::performOpenProject`) — this store only records what the backend
   * reports back. */
  openProject: (
    client: BridgeClient,
    path: string,
  ) => Promise<projectOpenResult.OpenProjectResultDto>;
  /** Closes the current project, if any. A harmless no-op when nothing is open, matching
   * `project/close`'s own backend contract. */
  closeProject: (client: BridgeClient) => Promise<void>;
  consumePendingActiveFile: () => string | null;
}

export const useProjectStore = create<ProjectStore>((set, get) => ({
  status: 'idle',
  project: null,
  layout: null,
  error: null,
  pendingActiveFile: null,
  restoreSession: async (client) => {
    const finishMeasurement = beginPerformanceMeasurement('session-restore');
    const operation = beginProjectRequest();
    set({ status: 'loading', error: null });
    try {
      const request = client.requestCancellable<undefined, projectSession.RestoreSessionDto>(
        'project/restore-session',
        undefined,
      );
      cancelProjectRequest = request.cancel;
      const result = await request.result;
      if (operation.generation !== projectGeneration) {
        return;
      }
      set({
        status: 'loaded',
        project: result.project ?? null,
        layout: result.layout ?? null,
      });
    } catch (error) {
      if (operation.generation !== projectGeneration) {
        return;
      }
      set({
        status: 'error',
        error: error instanceof BridgeRequestError ? error : null,
      });
    } finally {
      operation.finish();
      finishMeasurement();
    }
  },
  openProject: async (client, path) => {
    const finishMeasurement = beginPerformanceMeasurement('project-open');
    const operation = beginProjectRequest();
    set({ status: 'loading', error: null });
    const request = client.requestCancellable<
      { path: string },
      projectOpenResult.OpenProjectResultDto
    >('project/open', { path });
    cancelProjectRequest = request.cancel;
    try {
      const result = await request.result;
      if (operation.generation !== projectGeneration) {
        return result;
      }
      set({
        status: 'loaded',
        project: result.project,
        layout: result.layout ?? null,
        error: null,
        pendingActiveFile: result['active-file'] ?? null,
      });
      return result;
    } finally {
      operation.finish();
      finishMeasurement();
    }
  },
  closeProject: async (client) => {
    const finishMeasurement = beginPerformanceMeasurement('project-close');
    const operation = beginProjectRequest();
    const request = client.requestCancellable('project/close', undefined);
    cancelProjectRequest = request.cancel;
    try {
      await request.result;
      if (operation.generation === projectGeneration) {
        set({ status: 'idle', project: null, layout: null, error: null, pendingActiveFile: null });
      }
    } finally {
      operation.finish();
      finishMeasurement();
    }
  },
  consumePendingActiveFile: () => {
    const path = get().pendingActiveFile;
    if (path !== null) {
      set({ pendingActiveFile: null });
    }
    return path;
  },
}));
