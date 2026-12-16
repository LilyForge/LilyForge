// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * "Show me this in the catalogue", as one action every caller outside the panel uses.
 *
 * Focusing comes first deliberately, matching `grob-inspector/revealGrobInInspector.ts`'s own
 * arrangement and for its reason: `focusWorkbenchPanel` reopens the panel if the user had closed
 * it, so the entry lands in something already on screen rather than updating a hidden panel with no
 * visible feedback.
 *
 * Two shapes, because the design asks for two different jumps: *this exact entry*, and *the properties
 * this grob accepts* — the second is a filtered search, not an entry, and conflating them would
 * mean clicking a grob's name and landing on a property list with no way back to the grob.
 */

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { useCatalogStore, type CatalogKind } from '../stores/catalogStore.js';

/** Open one catalogue entry. */
export function openCatalogEntry(kind: CatalogKind, name: string): void {
  focusWorkbenchPanel('catalog');
  const client = getCurrentBridgeClient();
  if (client) {
    void useCatalogStore.getState().select(client, { kind, name });
  }
}

/**
 * Open the catalogue scoped to the properties one grob accepts — the "click from a selected
 * grob to its supported property catalog".
 *
 * The scope is the *interface closure*, which is what `\override` actually takes, so this is the
 * list a user needs when writing one rather than the shorter list of properties the grob happens
 * to carry a default for.
 */
export function openGrobPropertyCatalog(grob: string): void {
  focusWorkbenchPanel('catalog');
  const store = useCatalogStore.getState();
  store.setQuery({ grob, kind: 'property', text: '' });
  // Clear whatever entry was open: the user asked about a *list*, and leaving the previous grob's
  // detail beside it reads as if that grob were the one scoping the list.
  const client = getCurrentBridgeClient();
  if (client) {
    void store.select(client, null);
  }
}

/**
 * Search the catalogue for `text` — what a lookup from the editor does, since a word under the
 * caret may be a grob, a property, an interface, a context or none of them, and the catalogue is
 * what decides which. Opening it as an *entry* would require guessing the kind first.
 */
export function lookUpInCatalog(text: string): void {
  focusWorkbenchPanel('catalog');
  const store = useCatalogStore.getState();
  store.setQuery({ text, kind: null, grob: null });
  const client = getCurrentBridgeClient();
  if (client) {
    void store.select(client, null);
  }
}
