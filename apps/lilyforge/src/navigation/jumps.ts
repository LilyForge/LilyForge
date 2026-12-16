// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Replaying the two non-file kinds of navigation history entry.
 *
 * Split out of `navigationStore.ts` and imported lazily by it so that the history store — which
 * `editor/sync/fileSync.ts` imports, and therefore so does every module that opens a file — does
 * not statically pull in the preview's page renderer and the Grob Inspector along with it.
 */

import type { grobInspect } from '@lilyforge/lilybridge-client';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { useGrobInspectorStore } from '../grob-inspector/grobInspectorStore.js';
import { usePreviewStore } from '../preview/previewStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useTargetStore } from '../stores/targetStore.js';

/** Show `page` of `target`'s preview again, at the scroll offset it was left at. */
export async function jumpToPreviewPage(
  target: string,
  page: number,
  fraction: number,
): Promise<void> {
  focusWorkbenchPanel('previewArea');
  // The preview shows one target at a time, so going back to a page of another one has to select
  // that target first — otherwise the page number lands on the wrong score.
  const targets = useTargetStore.getState();
  if (targets.activeTargetId !== target && targets.targets.some((it) => it.id === target)) {
    targets.setActiveTarget(target);
  }
  usePreviewStore.getState().setScrollPosition({ page, fraction });
  return Promise.resolve();
}

/** Select `grob` in the Inspector again. */
export async function jumpToGrob(build: string, grob: grobInspect.GrobIdDto): Promise<void> {
  const client = getCurrentBridgeClient();
  if (!client) {
    return;
  }
  focusWorkbenchPanel('grobInspector');
  await useGrobInspectorStore.getState().revealGrob(client, build, grob);
}
