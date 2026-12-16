// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The status bar's report of any build under way, visible whichever panel is in front. Pressing it
 * brings the Build Manager forward, where the queue and its Cancel are.
 */

import { useTranslation } from 'react-i18next';
import { phaseLabel } from '../../build/phaseLabel.js';
import {
  formatClock,
  useActiveBuild,
  useElapsed,
  type ActiveBuild,
} from '../../build/activity/useActiveBuild.js';
import { Button } from '../../design-system/primitives/index.js';
import { focusWorkbenchPanel } from '../workbench/actions.js';
import '../../build/activity/BuildActivity.css';

function Running({ build }: { build: ActiveBuild }): React.JSX.Element {
  const { t } = useTranslation();
  const elapsed = useElapsed(build.entry['requested-at']);
  const step =
    build.entry.state === 'queued'
      ? t('build.phase.queued')
      : phaseLabel(t, build.phase ?? { phase: 'starting' });

  return (
    <span className="lf-status-bar__item lf-status-bar__activity">
      <span className="lf-activity-bar lf-status-bar__activity-bar" aria-hidden="true" />
      <Button
        variant="ghost"
        size="sm"
        className="lf-status-bar__button"
        onPress={() => { focusWorkbenchPanel('buildManager'); }}
      >
        {step}
      </Button>
      {/* The bar is a live region: the step is worth announcing when it changes, a clock that
          changes every second is not. */}
      <span className="lf-numeric" aria-live="off">
        {formatClock(elapsed)}
      </span>
    </span>
  );
}

export function BuildActivityStatus(): React.JSX.Element | null {
  const build = useActiveBuild();
  return build ? <Running key={build.entry.id} build={build} /> : null;
}
