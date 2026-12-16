// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Turning to another page by hand — the one thing single-page layout needs that continuous layout
 * gets from scrolling. The toolbar's buttons and the page's own keys both come through here, so a
 * page turn is clamped, stored and recorded for back/forward the same way whichever was used.
 */

import { recordLocation } from '../../navigation/navigationStore.js';
import { useTargetStore } from '../../stores/targetStore.js';
import { usePreviewStore } from '../previewStore.js';

export function goToPage(page: number, pageCount: number): void {
  const next = Math.min(Math.max(page, 1), Math.max(pageCount, 1));
  const { session, setScrollPosition } = usePreviewStore.getState();
  if (next === session.scrollPosition.page) {
    return;
  }
  setScrollPosition({ page: next, fraction: 0 });
  recordLocation({
    kind: 'preview',
    target: useTargetStore.getState().activeTargetId ?? '',
    page: next,
    fraction: 0,
    label: `p. ${String(next)}`,
  });
}
