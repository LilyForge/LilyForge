// SPDX-License-Identifier: GPL-3.0-or-later

/** The build a surface should report as under way, and what is known about it. */

import { useEffect, useState } from 'react';
import type { buildProgress, buildQueue } from '@lilyforge/lilybridge-client';
import { useBuildStore } from '../../stores/buildStore.js';

export interface ActiveBuild {
  entry: buildQueue.BuildQueueEntryDto;
  /** The last step the build announced, or `undefined` before the first. */
  phase: buildProgress.BuildPhaseEntryDto['phase'] | undefined;
  /** How long the most recent successful build of the same kind took, in milliseconds. */
  previousMs: number | undefined;
}

function producedInspectionData(entry: buildQueue.BuildHistoryEntryDto): boolean {
  return entry.outcome.artifacts.some((artifact) => artifact.kind.kind === 'manifest');
}

/**
 * The running build, else the first one waiting. With `inspectionOnly`, only builds asked for with
 * inspection count: a panel waiting for inspection data is not helped by news of an ordinary build.
 *
 * "The same kind" for {@link ActiveBuild.previousMs} means the same target and profile, and the
 * same side of inspection — an inspected build takes several times as long as an ordinary one, so
 * one says nothing about the other.
 */
export function useActiveBuild({ inspectionOnly = false } = {}): ActiveBuild | undefined {
  const queue = useBuildStore((store) => store.queue);
  const progress = useBuildStore((store) => store.progress);
  const history = useBuildStore((store) => store.history);
  const inspectionIds = useBuildStore((store) => store.inspectionIds);

  const candidates = inspectionOnly ? queue.filter((entry) => inspectionIds[entry.id]) : queue;
  const entry = candidates.find((candidate) => candidate.state === 'running') ?? candidates[0];
  if (!entry) {
    return undefined;
  }
  const inspected = inspectionIds[entry.id] === true;
  const previous = history.find(
    (past) =>
      past['target-id'] === entry['target-id']
      && past.profile === entry.profile
      && (past.outcome.status.status === 'succeeded'
        || past.outcome.status.status === 'succeeded-with-warnings')
      && producedInspectionData(past) === inspected,
  );
  return { entry, phase: progress[entry.id]?.phase, previousMs: previous?.['duration-ms'] };
}

/** `minutes:seconds`, for a time that is being watched. */
export function formatClock(milliseconds: number): string {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  return `${String(Math.floor(seconds / 60))}:${String(seconds % 60).padStart(2, '0')}`;
}

/** The time since `since` (milliseconds since the Unix epoch), updated every second. */
export function useElapsed(since: number): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, []);
  return Math.max(0, now - since);
}
