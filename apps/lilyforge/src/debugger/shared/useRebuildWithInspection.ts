// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The "Rebuild with Inspection" affordance
 * every debugger panel (`CollisionsPanel`, `SpacingPanel`, `ExplanationPanel`) needed whenever it
 * has no instrumented build to analyse yet — previously copy-pasted three times (its own
 * `rebuilding` state, its own `handleRebuild`, its own pair of `Button`s), with no guarantee the
 * three copies stayed behaviourally or visually identical. One hook, one component
 * (`RebuildWithInspectionAction.tsx`) now back all three, so "the same condition does not use a
 * different visual treatment in every debugger panel" is structural, not a convention to
 * remember.
 */

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { useActiveBuild } from '../../build/activity/useActiveBuild.js';
import { withTrustConfirmation } from '../../trust/withTrustConfirmation.js';

export interface RebuildWithInspection {
  /** From the request until the build has finished, however it was started from one of these
   * panels: asking for it again meanwhile would restart it. */
  rebuilding: boolean;
  /** `false` when there is currently no bridge connection to rebuild through — every caller
   * already disables its own trigger on this, matching the three original implementations. */
  canRebuild: boolean;
  rebuild: () => void;
}

export function useRebuildWithInspection(): RebuildWithInspection {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const runBuild = useBuildStore((store) => store.run);
  const [requesting, setRequesting] = useState(false);
  const active = useActiveBuild({ inspectionOnly: true });

  const rebuild = (): void => {
    if (!client) {
      return;
    }
    setRequesting(true);
    withTrustConfirmation(t('debugger.rebuild'), (trust) => runBuild(client, { trust, instrumented: true }))
      .catch(() => {
        // A trust refusal the user declined, or any other failure: `runBuild` already recorded it
        // in `store.error`, rendered by each panel's own error banner — nothing further to do
        // here but stop the spinner.
      })
      .finally(() => {
        setRequesting(false);
      });
  };

  return {
    rebuilding: requesting || active !== undefined,
    canRebuild: Boolean(client),
    rebuild,
  };
}
