// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Build Manager's client-side state: the
 * queue/history snapshot `build/queue` and `build/queue-changed` both carry, plus per-build
 * progress and log streams from `build/{id}/progress`/`build/{id}/log`. Holds exactly the
 * bridge-DTO shapes those three sources produce — matching every other store's own convention
 * ("stores hold exactly bridge-DTO shapes; no selector computes a decision"): which entries are
 * queued vs. running is `BuildQueueEntryDto.state`, already decided server-side by
 * `Scheduler::status`, never re-derived here.
 */

import { create } from 'zustand';
import type {
  buildQueue,
  buildProgress,
  buildLog,
  buildToolchainList,
  buildRunAccepted,
  targetBuildManyResult,
} from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { beginPerformanceMeasurement } from '../performance.js';
import type { BridgeClient } from '../bridge/client.js';
import { useNotificationsStore } from './notificationsStore.js';
import { statusTone, statusLabel } from '../build/statusPresentation.js';
import i18next from '../i18n/index.js';

export interface BuildStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  queue: buildQueue.BuildQueueEntryDto[];
  history: buildQueue.BuildHistoryEntryDto[];
  /** Keyed by `BuildQueueEntryDto.id`. Cleared for an id once it leaves `queue` into `history` (see
   * the `build/queue-changed` handling in `init` below) — a finished build's own
   * `BuildHistoryEntryDto.outcome.log` is the record of it from then on, not this transient stream. */
  progress: Record<string, buildProgress.BuildPhaseEntryDto>;
  logs: Record<string, buildLog.BuildLogDto>;
  /** The ids of the builds this session asked for with inspection. A queue entry does not say
   * which it is, and a panel waiting for inspection data has to know. Ids are never reused. */
  inspectionIds: Readonly<Record<string, true>>;
  toolchains: buildToolchainList.ToolchainDto[];
  autoBuild: boolean;
  error: BridgeRequestError | null;

  /** Subscribe to the three `build/*` event topics and fetch the initial snapshot. Idempotent per
   * client: calling it again with the same client this store already initialised for is a no-op,
   * so mounting the Build Manager panel more than once (a second dockview group, React strict
   * mode) does not double-subscribe. */
  init: (client: BridgeClient) => void;
  refresh: (client: BridgeClient) => Promise<void>;
  loadToolchains: (client: BridgeClient) => Promise<void>;
  run: (
    client: BridgeClient,
    // `instrumented` requests `groblens`'s probe, the
    // Grob Inspector's own "rebuild with inspection enabled" action. `target` names the build
    // target this request is for, so a target-scoped toolchain binding is considered; `toolchain`
    // is a one-build override that persists nothing.
    params: {
      entry?: string;
      profile?: string;
      target?: string;
      toolchain?: string;
      trust?: boolean;
      instrumented?: boolean;
      // Also write the performance trace score following needs.
      'performance-trace'?: boolean;
      // Which reading of the score the MIDI file is. Omitted to follow whatever
      // a playback session is already proofreading this target in.
      interpretation?: 'as-written' | 'interpreted';
    },
  ) => Promise<string | undefined>;
  /** Build a set of targets, or every available one when `ids` is omitted. Expanded into
   * ordinary `build/run` requests on the backend, so the existing scheduler bounds the concurrency
   * — never a second scheduler here. */
  buildMany: (
    client: BridgeClient,
    params: { ids?: string[]; trust?: boolean; toolchain?: string },
  ) => Promise<void>;
  cancel: (client: BridgeClient, id: string) => Promise<void>;
  cancelAll: (client: BridgeClient) => Promise<void>;
  setAutoBuild: (client: BridgeClient, enabled: boolean) => Promise<void>;
}

let subscribedClient: BridgeClient | undefined;
let unsubscribe: (() => void) | undefined;

/** A toast for a finished build, with the full error chain attached only for a genuine
 * failure — a build that only warns is never presented as one (`docs/BUILDS.md`'s own exit-code
 * distinction, AC-2). */
function notifyBuildFinished(entry: buildQueue.BuildHistoryEntryDto): void {
  const tone = statusTone(entry.outcome.status);
  const level = tone === 'error' ? 'error' : tone === 'warning' ? 'warning' : 'info';
  // A failure that is *about the toolchain* offers the Toolchain Manager
  // directly, from the toast and from history. Detected from the outcome rather than from the
  // request, because a build can fail this way after starting — a binary that moved between the
  // resolution and the spawn — and because the `NotRun` reason is where the backend actually says
  // so. A build that failed for a reason the manager cannot fix offers nothing, rather than
  // offering an action that would waste the user's time.
  const toolchainProblem =
    entry.outcome.status.status === 'not-run'
    && /lilypond|toolchain/i.test(entry.outcome.status.reason);
  useNotificationsStore.getState().push({
    level,
    title: i18next.t('notifications.buildFinished', {
      status: statusLabel(i18next.t.bind(i18next), entry.outcome.status),
    }),
    message: entry.outcome.status.status === 'not-run'
      ? entry.outcome.status.reason
      : entry.outcome.diagnostics.length > 0
        ? `${String(entry.outcome.diagnostics.length)} diagnostic(s)`
        : undefined,
    detail: level === 'error' ? entry.outcome.log || undefined : undefined,
    actions: toolchainProblem
      ? [
          {
            commandId: 'toolchain.manage',
            label: i18next.t('commands.notifications.openToolchainManager'),
          },
        ]
      : undefined,
  });
}

export const useBuildStore = create<BuildStore>((set, get) => ({
  status: 'idle',
  queue: [],
  history: [],
  progress: {},
  logs: {},
  inspectionIds: {},
  toolchains: [],
  autoBuild: false,
  error: null,

  init: (client) => {
    if (subscribedClient === client) {
      return;
    }
    unsubscribe?.();
    subscribedClient = client;
    unsubscribe = client.onEvent((event) => {
      if (event.topic === 'build/queue-changed') {
        const snapshot = event.payload as buildQueue.BuildQueueSnapshotDto;
        const activeIds = new Set(snapshot.queue.map((entry) => entry.id));
        set((state) => {
          // Notify for every history entry that was not there a moment ago — a build just
          // finished. Compared against this store's own previous `history`, not derived
          // from `queue`, so a build id never gets a duplicate toast on a later unrelated event.
          const previousIds = new Set(state.history.map((entry) => entry.id));
          for (const entry of snapshot.history) {
            if (!previousIds.has(entry.id)) {
              notifyBuildFinished(entry);
            }
          }
          // Drop transient progress/log state for anything that just left the queue (moved into
          // history, or was never valid) — otherwise a stale progress line lingers forever for an
          // id that will never be reused.
          const progress = Object.fromEntries(
            Object.entries(state.progress).filter(([id]) => activeIds.has(id)),
          );
          const logs = Object.fromEntries(Object.entries(state.logs).filter(([id]) => activeIds.has(id)));
          return { status: 'loaded', queue: snapshot.queue, history: snapshot.history, progress, logs };
        });
        return;
      }
      const progressMatch = /^build\/([^/]+)\/progress$/.exec(event.topic);
      if (progressMatch?.[1]) {
        const id = progressMatch[1];
        const entry = event.payload as buildProgress.BuildPhaseEntryDto;
        set((state) => ({ progress: { ...state.progress, [id]: entry } }));
        return;
      }
      const logMatch = /^build\/([^/]+)\/log$/.exec(event.topic);
      if (logMatch?.[1]) {
        const id = logMatch[1];
        const entry = event.payload as buildLog.BuildLogDto;
        set((state) => ({ logs: { ...state.logs, [id]: entry } }));
      }
    });
    void get().refresh(client);
  },

  refresh: async (client) => {
    set({ status: get().status === 'idle' ? 'loading' : get().status, error: null });
    try {
      const snapshot = await client.request<undefined, buildQueue.BuildQueueSnapshotDto>(
        'build/queue',
        undefined,
      );
      set({ status: 'loaded', queue: snapshot.queue, history: snapshot.history });
    } catch (error) {
      set({ status: 'error', error: error instanceof BridgeRequestError ? error : null });
    }
  },

  loadToolchains: async (client) => {
    try {
      const result = await client.request<undefined, buildToolchainList.ToolchainListDto>(
        'build/toolchain-list',
        undefined,
      );
      set({ toolchains: result.toolchains });
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
    }
  },

  run: async (client, params) => {
    const finishMeasurement = beginPerformanceMeasurement(
      params.instrumented ? 'instrumented-build-admission' : 'build-admission',
    );
    let result: buildRunAccepted.BuildRunAcceptedDto;
    try {
      result = await client.request<typeof params, buildRunAccepted.BuildRunAcceptedDto>(
        'build/run',
        params,
      );
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
      // Rethrown (not merely recorded in `error`) so `withTrustConfirmation` — which detects a
      // trust refusal by catching a thrown error, not by polling store state — can see it. Every
      // caller that does not itself need the trust-retry dance already wraps this call in its own
      // try/catch (`registerDefaultCommands.ts`'s `build.start`/`build.check`).
      throw error;
    } finally {
      finishMeasurement();
    }
    if (params.instrumented) {
      set((state) => ({ inspectionIds: { ...state.inspectionIds, [result.id]: true } }));
      // Waited for, so that whoever asked sees the build in the queue the moment its request
      // returns: a gap there would offer the same build again, and asking again restarts it.
      await get().refresh(client);
    } else {
      void get().refresh(client);
    }
    return result.id;
  },

  buildMany: async (client, params) => {
    try {
      const result = await client.request<
        typeof params,
        targetBuildManyResult.BuildTargetsResultDto
      >('target/build-many', params);
      void get().refresh(client);
      // A partial success is the ordinary case — four parts build and a fifth has a broken
      // include — so a refusal is reported beside what did start, never as a failure of the whole
      // request.
      if (result.refused.length > 0) {
        useNotificationsStore.getState().push({
          level: 'warning',
          title: i18next.t('notifications.buildFinished', {
            status: `${String(result.accepted.length)}/${String(
              result.accepted.length + result.refused.length,
            )}`,
          }),
          message: result.refused
            .map((refused) => `${refused['target-id']}: ${refused.reason}`)
            .join('; '),
        });
      }
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
      throw error;
    }
  },

  cancel: async (client, id) => {
    await client.request('build/cancel', { id }).catch(() => {
      // A cancel for an id that already finished is a harmless no-op on the backend
      // (`crates/lilybridge/src/handlers.rs::handle_build_cancel`); nothing to surface here.
    });
  },

  cancelAll: async (client) => {
    const { queue } = get();
    await Promise.all(queue.map((entry) => client.request('build/cancel', { id: entry.id })));
  },

  setAutoBuild: async (client, enabled) => {
    set({ autoBuild: enabled });
    try {
      await client.request('build/set-auto-build', { enabled });
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
    }
  },
}));
