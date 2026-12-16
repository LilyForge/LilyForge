// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * **Switching what playback plays**: build this target in the other reading of
 * the score, then reopen the session on its MIDI at the same position.
 *
 * Nothing musical happens here. The mode is a parameter of `build/run`; LilyPond does the
 * interpreting, and the bridge reopens the session through the same `playback/resume` path a stale
 * artifact uses, so speed, mutes and solos carry over. After the first build of each mode the build
 * is a cache hit, because the two modes occupy distinct cache entries.
 *
 * A build in the other mode is never announced as a **stale artifact**: the proofreader asked for
 * it, and nothing about their score changed.
 */

import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useBuildStore } from '../stores/buildStore.js';
import { previewTargetId, useTargetStore } from '../stores/targetStore.js';
import { withTrustConfirmation } from '../trust/withTrustConfirmation.js';
import { usePlaybackStore, type Interpretation } from './playbackStore.js';

/** How long to wait for the requested build to reach history before giving up. */
const BUILD_DEADLINE_MS = 120_000;

/** The history entry for `id`, once the build that produced it has finished. */
function awaitBuild(id: string): Promise<boolean> {
  const finished = () => useBuildStore.getState().history.some((entry) => entry.id === id);
  if (finished()) {
    return Promise.resolve(true);
  }
  return new Promise((resolve) => {
    const stop = (answer: boolean) => {
      clearTimeout(timer);
      unsubscribe();
      resolve(answer);
    };
    const timer = setTimeout(() => {
      stop(false);
    }, BUILD_DEADLINE_MS);
    const unsubscribe = useBuildStore.subscribe(() => {
      if (finished()) {
        stop(true);
      }
    });
  });
}

export function useInterpretationSwitch(): (mode: Interpretation) => void {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const run = useBuildStore((store) => store.run);
  const targetId = useTargetStore(previewTargetId);
  return useCallback(
    (mode: Interpretation) => {
      if (!client) {
        return;
      }
      const store = usePlaybackStore;
      void withTrustConfirmation(t('playback.interpretation.switching'), (trust) =>
        run(client, {
          trust,
          target: targetId ?? undefined,
          // The rebuild must stay followable, exactly as "Rebuild with following" does.
          'performance-trace': true,
          interpretation: mode,
        }),
      )
        .then(async (id) => {
          if (id === undefined) {
            return;
          }
          if (await awaitBuild(id)) {
            await store.getState().resume(client, id);
          }
        })
        .catch(() => {
          // Declined or failed: the Build Manager already shows why.
        });
    },
    [client, run, t, targetId],
  );
}
