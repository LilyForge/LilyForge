// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * "Show me this grob in the Inspector", as one action every caller outside this panel uses —
 * A contextual action must focus the
 * panel that will show its result, rather than updating a hidden panel with no visible feedback.
 * Focusing comes first deliberately: `shell/workbench/actions.ts::focusWorkbenchPanel` reopens
 * the panel if the user had closed it, so the selection lands in something already on screen.
 *
 * The jump is also a navigation-history entry, recorded here because this is the one route into the Inspector
 * from outside it.
 */

import type { grobInspect } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { grobIdLabel } from '../grob/grobId.js';
import { recordLocation } from '../navigation/navigationStore.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useGrobInspectorStore } from './grobInspectorStore.js';

export async function revealGrobInInspector(
  client: BridgeClient,
  buildId: string,
  id: grobInspect.GrobIdDto,
): Promise<void> {
  focusWorkbenchPanel('grobInspector');
  recordLocation({ kind: 'grob', build: buildId, grob: id, label: grobIdLabel(id) });
  await useGrobInspectorStore.getState().revealGrob(client, buildId, id);
}
