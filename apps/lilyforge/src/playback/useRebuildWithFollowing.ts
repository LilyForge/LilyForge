// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * **Rebuild with following**: build the Preview's target with the performance
 * trace score following needs, through the ordinary trust gate.
 */

import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useBuildStore } from '../stores/buildStore.js';
import { previewTargetId, useTargetStore } from '../stores/targetStore.js';
import { withTrustConfirmation } from '../trust/withTrustConfirmation.js';

export function useRebuildWithFollowing(): () => void {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const run = useBuildStore((store) => store.run);
  return useCallback(() => {
    if (!client) {
      return;
    }
    const target = previewTargetId(useTargetStore.getState()) ?? undefined;
    void withTrustConfirmation(t('playback.rebuildWithFollowing'), (trust) =>
      run(client, { trust, target, 'performance-trace': true }),
    ).catch(() => {
      // Declined or failed: the Build Manager already shows why.
    });
  }, [client, run, t]);
}
