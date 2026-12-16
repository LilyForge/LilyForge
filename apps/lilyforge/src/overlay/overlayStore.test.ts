// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { useOverlayStore } from './overlayStore.js';

describe('overlayStore', () => {
  it('defaults to only the extents layer visible', () => {
    const state = useOverlayStore.getState();
    expect(state.visible).toEqual({
      extents: true,
      skylines: false,
      parentage: false,
      references: false,
    });
  });

  it('toggleLayer flips exactly the named layer, leaving the others untouched', () => {
    useOverlayStore.getState().toggleLayer('skylines');
    expect(useOverlayStore.getState().visible).toEqual({
      extents: true,
      skylines: true,
      parentage: false,
      references: false,
    });

    useOverlayStore.getState().toggleLayer('extents');
    expect(useOverlayStore.getState().visible.extents).toBe(false);
    expect(useOverlayStore.getState().visible.skylines).toBe(true);
  });

  it('shows hover info by default, and toggleHoverInfo flips it', () => {
    expect(useOverlayStore.getState().hoverInfo).toBe(true);
    useOverlayStore.getState().toggleHoverInfo();
    expect(useOverlayStore.getState().hoverInfo).toBe(false);
    useOverlayStore.getState().toggleHoverInfo();
    expect(useOverlayStore.getState().hoverInfo).toBe(true);
  });
});
