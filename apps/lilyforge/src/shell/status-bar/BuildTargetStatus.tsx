// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The status bar's build item: **what am I building, and what is it doing?**
 *
 * # Why this is in the status bar and not only in the Build Manager
 *
 * Build state used to live entirely inside the Build Manager panel and its toasts. A user with the
 * panel closed — which is most of the time, because a build panel is not something you watch — had
 * no way to tell a running build from a finished one, and no way to tell *which* target either
 * referred to. Both facts belong where a workbench puts the state of the thing you are working on.
 *
 * # The live region
 *
 * A state change needs an accessible announcement. The item's own
 * text is inside `role="status"` (the status bar's row already carries it), and the visually hidden
 * span announces the *transition* in a full sentence — "Build running: Violin part" — because
 * "Running" alone, read out of context by a screen reader, does not say what is running.
 *
 * # Clicking it
 *
 * Opens the Build Manager panel, which is where the queue, the history and the cancel control are.
 * A status-bar item that showed a state and offered no route to it would be exactly the
 * discoverability gap this closes.
 */

import { useTranslation } from 'react-i18next';

import { Button } from '../../design-system/primitives/index.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { findTarget, useTargetStore } from '../../stores/targetStore.js';
import { focusWorkbenchPanel } from '../workbench/actions.js';

/** What the active target's build is doing right now, from the queue the backend reports. */
function activity(
  queue: { 'target-id': string; state: string }[],
  targetId: string | null,
): 'running' | 'queued' | 'idle' {
  if (targetId === null) {
    return 'idle';
  }
  const entry = queue.find((row) => row['target-id'] === targetId);
  if (!entry) {
    return 'idle';
  }
  return entry.state === 'running' ? 'running' : 'queued';
}

export function BuildTargetStatus(): React.JSX.Element | null {
  const { t } = useTranslation();
  const targets = useTargetStore((store) => store.targets);
  const activeTargetId = useTargetStore((store) => store.activeTargetId);
  const pinnedTargetId = useTargetStore((store) => store.pinnedTargetId);
  const queue = useBuildStore((store) => store.queue);

  // Nothing to say when the project has no entry point at all — a library of `.ily` files. An
  // empty item would be one more thing in the status bar meaning nothing.
  if (targets.length === 0) {
    return null;
  }

  const target = findTarget({ targets }, activeTargetId);
  const name = target?.name ?? t('shell.statusBar.target.none');
  const state = activity(queue, activeTargetId);
  const label =
    state === 'running'
      ? t('shell.statusBar.target.building', { name })
      : state === 'queued'
        ? t('shell.statusBar.target.queued', { name })
        : t('shell.statusBar.target.idle', { name });

  return (
    <span className="lf-status-bar__item" data-build-state={state}>
      <Button
        variant="ghost"
        size="sm"
        className="lf-status-bar__button"
        aria-label={t('shell.statusBar.target.label', { name })}
        onPress={() => { focusWorkbenchPanel('buildManager'); }}
      >
        {label}
        {pinnedTargetId === activeTargetId && pinnedTargetId !== null ? (
          <span aria-hidden="true" className="lf-status-bar__pin">●</span>
        ) : null}
      </Button>
      {/* The transition, in a sentence. Separate from the button's own label so a screen reader
          announces "Build running: Violin part" rather than re-reading the whole control. */}
      <span className="lf-visually-hidden" role="status" aria-live="polite">
        {t('shell.statusBar.target.announce', { status: state, name })}
      </span>
    </span>
  );
}
