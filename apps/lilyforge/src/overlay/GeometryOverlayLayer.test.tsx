// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The grob inspector's alignment rule ("an overlay
 * extent box aligns pixel-correctly with its grob's rendered stencil at 50%, 100% and 200% zoom")
 * — proven here at the level this component actually controls: the `viewBox` stays fixed to the
 * page's own measured intrinsic size regardless of zoom, only `width`/`height` change (to the
 * exact CSS pixel box `PreviewPages.tsx` already computed for the underlying page), and a
 * primitive's own coordinates are never touched. Alignment itself is then the browser's own
 * `viewBox`-to-CSS-box scaling — the identical, already-trusted mechanism the underlying page SVG
 * relies on (see this file's own module doc) — not something this component (or this test)
 * recomputes.
 */

import { describe, expect, it, vi } from 'vitest';
import { render, waitFor } from '@testing-library/react';
import type { BridgeClient } from '../bridge/client.js';
import { GeometryOverlayLayer } from './GeometryOverlayLayer.js';
import { useOverlayStore } from './overlayStore.js';

function mockClient(scene: unknown): BridgeClient {
  const request = vi.fn().mockResolvedValue(scene);
  return { request } as unknown as BridgeClient;
}

const EXTENT_BOX_SCENE = {
  page: 0,
  primitives: [
    {
      kind: 'extent-box',
      grob: {
        'grob-type': 'NoteHead',
        'context-path': ['Voice'],
        moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
        ordinal: 0,
      },
      min: { x: 2, y: 3 },
      max: { x: 6, y: 9 },
    },
  ],
};

// A fixed intrinsic page size — never varies with zoom, matching `PreviewPage.tsx`'s own
// `onMeasuredViewBox` reporting the SVG's *intrinsic* size, independent of how large it is drawn.
const VIEW_BOX = { width: 210, height: 297 };

describe('GeometryOverlayLayer alignment', () => {
  it.each([
    { label: '50% zoom', width: 105, height: 148.5 },
    { label: '100% zoom', width: 210, height: 297 },
    { label: '200% zoom', width: 420, height: 594 },
  ])('keeps the viewBox fixed and only resizes the CSS box at $label', async ({ width, height }) => {
    const client = mockClient(EXTENT_BOX_SCENE);
    const { container } = render(
      <GeometryOverlayLayer
        client={client}
        buildId="build-1"
        page={0}
        width={width}
        height={height}
        viewBox={VIEW_BOX}
      />,
    );

    await waitFor(() => {
      expect(container.querySelector('rect.lf-geometry-overlay__extent-box')).not.toBeNull();
    });
    const svg = container.querySelector('svg.lf-geometry-overlay');
    expect(svg).not.toBeNull();
    // The CSS box tracks the requested zoom level exactly — this is the only thing that changes.
    expect(svg?.getAttribute('width')).toBe(String(width));
    expect(svg?.getAttribute('height')).toBe(String(height));
    // The viewBox — the coordinate space every primitive's own numbers are expressed in — never
    // changes with zoom; it is the page's fixed intrinsic size.
    expect(svg?.getAttribute('viewBox')).toBe(`0 0 ${String(VIEW_BOX.width)} ${String(VIEW_BOX.height)}`);

    // The primitive's own coordinates are rendered unchanged, regardless of the CSS box size —
    // zoom is achieved entirely by the browser's own viewBox-to-CSS-box scaling, never by this
    // component recomputing a primitive's position for the current zoom level.
    const rect = container.querySelector('rect.lf-geometry-overlay__extent-box');
    expect(rect?.getAttribute('x')).toBe('2');
    expect(rect?.getAttribute('y')).toBe('3');
    expect(rect?.getAttribute('width')).toBe('4');
    expect(rect?.getAttribute('height')).toBe('6');
  });

  it('draws a skyline gap as a pen-lift, never a diagonal line across it', async () => {
    // Regression test for the "zigzag mess" bug: a single `<polyline>` through every building's
    // endpoints in array order drew a diagonal line straight across a real gap between two
    // buildings (`groblens::geometry::Skyline`'s own doc: a gap means "no obstruction here", never
    // a fabricated slope) — harmless for one grob's own tiny skyline, glaring for the merged,
    // multi-building per-system skyline `crates/lilybridge/src/grob.rs::build_skyline_primitives`
    // now produces. Two buildings with a real gap between x=4 and x=10 must render as two
    // disconnected `M...L...` segments in the path's own `d`, not one connected shape.
    const scene = {
      page: 0,
      primitives: [
        {
          kind: 'skyline-outline',
          grob: {
            'grob-type': 'NoteHead',
            'context-path': ['Voice'],
            moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
            ordinal: 0,
          },
          axis: 'x',
          buildings: [
            { start: 0, end: 4, height: 5 },
            { start: 10, end: 14, height: 5 },
          ],
        },
      ],
    };
    // The `skylines` layer defaults to hidden (`overlayStore.ts`'s own default) — switch it on so
    // this test exercises the same rendering path a user toggling the layer on would see.
    useOverlayStore.setState((state) => ({ visible: { ...state.visible, skylines: true } }));

    const client = mockClient(scene);
    const { container } = render(
      <GeometryOverlayLayer
        client={client}
        buildId="build-1"
        page={0}
        width={210}
        height={297}
        viewBox={VIEW_BOX}
      />,
    );

    await waitFor(() => {
      expect(container.querySelector('path.lf-geometry-overlay__skyline')).not.toBeNull();
    });
    const path = container.querySelector('path.lf-geometry-overlay__skyline');
    expect(path?.getAttribute('d')).toBe('M 0,5 L 4,5 M 10,5 L 14,5');
  });

  it('renders nothing until a viewBox has been measured', () => {
    const client = mockClient(EXTENT_BOX_SCENE);
    const { container } = render(
      <GeometryOverlayLayer
        client={client}
        buildId="build-1"
        page={0}
        width={210}
        height={297}
        viewBox={undefined}
      />,
    );
    expect(container.querySelector('svg.lf-geometry-overlay')).toBeNull();
  });
});
