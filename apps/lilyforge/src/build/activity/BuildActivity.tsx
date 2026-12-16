// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A build that is under way, shown where somebody is waiting for it: a moving bar, the step last
 * announced, the time so far, how long it took last time, and the way to stop it.
 *
 * The bar is indeterminate on purpose. LilyPond reports no fraction of the work done, and on a long
 * score it says nothing at all for most of it; the running clock is what shows that time is passing
 * and the bar that the build is still queued or running.
 */

import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { Button } from '../../design-system/primitives/index.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { phaseLabel } from '../phaseLabel.js';
import { formatClock, useActiveBuild, useElapsed, type ActiveBuild } from './useActiveBuild.js';
import './BuildActivity.css';

function RunningBuild({ build }: { build: ActiveBuild }): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const cancel = useBuildStore((store) => store.cancel);
  const elapsed = useElapsed(build.entry['requested-at']);
  const step =
    build.entry.state === 'queued'
      ? t('build.phase.queued')
      : phaseLabel(t, build.phase ?? { phase: 'starting' });

  return (
    <div className="lf-build-activity">
      <div
        className="lf-activity-bar"
        role="progressbar"
        aria-label={t('build.activity.label')}
        aria-valuetext={step}
      />
      <div className="lf-build-activity__row">
        <span className="lf-build-activity__step" role="status">
          {step}
        </span>
        <span className="lf-build-activity__time lf-numeric">{formatClock(elapsed)}</span>
        {build.previousMs !== undefined ? (
          <span className="lf-build-activity__previous">
            {t('build.activity.lastTime', { duration: formatClock(build.previousMs) })}
          </span>
        ) : null}
        <Button
          variant="secondary"
          size="sm"
          className="lf-build-activity__cancel"
          isDisabled={!client}
          onPress={() => {
            if (client) {
              void cancel(client, build.entry.id);
            }
          }}
        >
          {t('build.activity.cancel')}
        </Button>
      </div>
    </div>
  );
}

export interface InspectionActivityProps {
  /** What stands here while no build is under way. A panel with no inspection data yet passes its
   * empty state, so the running build takes its place: stacked under it, the build fell below the
   * bottom of a panel at its usual height. */
  fallback?: React.ReactNode;
}

/** The inspection build a diagnostic panel is waiting for, or `fallback` when none is under way. */
export function InspectionActivity({ fallback = null }: InspectionActivityProps): React.ReactNode {
  const build = useActiveBuild({ inspectionOnly: true });
  // Keyed by the build, so the clock of one never carries into the next.
  return build ? <RunningBuild key={build.entry.id} build={build} /> : fallback;
}
