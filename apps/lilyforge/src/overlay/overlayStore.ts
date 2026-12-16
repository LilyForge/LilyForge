// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Geometry Overlay's own client-side state: which
 * of the four layers (extents, skylines, parentage, references) are currently visible. Genuinely
 * client-only presentation state with no backend DTO opinion — the same kind of documented
 * exception `preview/previewStore.ts`'s own module doc explains for zoom/scroll — never a decision
 * about *what* geometry exists, only which of it is drawn right now.
 */

import { create } from 'zustand';

export type OverlayLayer = 'extents' | 'skylines' | 'parentage' | 'references';

export const OVERLAY_LAYERS: readonly OverlayLayer[] = [
  'extents',
  'skylines',
  'parentage',
  'references',
];

export interface OverlayState {
  visible: Record<OverlayLayer, boolean>;
  toggleLayer: (layer: OverlayLayer) => void;
  /** Whether resting the pointer on a grob shows its quick-info card (`preview/hover/`). */
  hoverInfo: boolean;
  toggleHoverInfo: () => void;
}

export const useOverlayStore = create<OverlayState>((set) => ({
  visible: {
    extents: true,
    skylines: false,
    parentage: false,
    references: false,
  },
  toggleLayer: (layer) => {
    set((state) => ({ visible: { ...state.visible, [layer]: !state.visible[layer] } }));
  },
  hoverInfo: true,
  toggleHoverInfo: () => {
    set((state) => ({ hoverInfo: !state.hoverInfo }));
  },
}));
