// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Geometry Overlay: draws `groblens`'s overlay
 * primitives on top of the score preview, in exact alignment with it.
 *
 * # Alignment, without a second transform
 *
 * `OverlayPrimitiveDto` coordinates are already absolute, in the SVG user-unit space the preview's
 * own page SVG uses natively ("the two coincide 1:1" — `groblens::overlay::OverlayPrimitive`'s own
 * doc). This layer therefore never computes a zoom/pan transform of its own: it is an `<svg>`
 * sized with the **exact same** CSS `width`/`height` `PreviewPages.tsx` already computed for the
 * underlying page (`widthFor`/`heightFor`, passed straight through as props), with its `viewBox`
 * set to the page's own measured intrinsic size (`PreviewPage.tsx`'s `onMeasuredViewBox`, the same
 * presentation-only measurement that page already takes for its aspect ratio). The browser's own
 * `viewBox`-to-CSS-box scaling — the identical mechanism the underlying page SVG itself relies on
 * — is what keeps the two in alignment at every zoom level, not a value this component computes.
 *
 * # Real, multi-page-safe page numbers
 *
 * `groblens::query::SpatialIndex`/`OverlayScene` group primitives by `groblens::model::GrobNode
 * ::page`. The manifest's own probe-written value is always `0` (page-breaking runs after the
 * probe's hook fires), but `crates/lilybridge/src/grob.rs::build_index` correlates the real,
 * 1-based page in from the build's own SVG output before this component ever sees a `page`
 * number (`groblens::model::GrobTree::apply_svg_pages`, `docs/BRIDGE-PROTOCOL.md` §8's now-closed
 * finding). `page` here is therefore the same 1-based number `PreviewPages.tsx`'s own
 * `handleScroll`/`svgArtifactIndices.indexOf(...) + 1` already uses for `scrollPosition.page` —
 * the Nth SVG artifact, in build-artifact order.
 */

import { useEffect, useMemo, useState } from 'react';
import type { geometrySceneResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { fetchOverlayScene } from '../grob/grobActions.js';
import { useOverlayStore, type OverlayLayer } from './overlayStore.js';
import './GeometryOverlayLayer.css';

/** Mirrors `groblens::overlay::primitive::OverlayPrimitive::layer()`'s own fixed mapping exactly
 * — a static correspondence between a primitive's shape (already fully carried by its own `kind`
 * discriminant) and which toggle controls it, never a runtime decision over measured data. See
 * `crates/lilybridge/src/dto/geometry.rs::OverlayPrimitiveDto`'s own doc for why this mapping is
 * not duplicated as a wire field: it is redundant with `kind`, which is already present. */
function layerOf(primitive: geometrySceneResult.OverlayPrimitiveDto): OverlayLayer {
  switch (primitive.kind) {
    case 'extent-box':
      return 'extents';
    case 'skyline-outline':
      return 'skylines';
    case 'parent-relation-line':
      return 'parentage';
    case 'reference-point-marker':
    case 'anchor-point':
      return 'references';
  }
}

export interface GeometryOverlayLayerProps {
  client: BridgeClient | undefined;
  buildId: string;
  /** The real, 1-based page number — see this file's own doc for where it comes from. */
  page: number;
  /** The same CSS pixel box `PreviewPage.tsx` was given for this page — never recomputed here. */
  width: number;
  height: number;
  /** The page's own measured intrinsic `viewBox` size (`PreviewPage.tsx`'s `onMeasuredViewBox`). */
  viewBox: { width: number; height: number } | undefined;
}

export function GeometryOverlayLayer({
  client,
  buildId,
  page,
  width,
  height,
  viewBox,
}: GeometryOverlayLayerProps): React.JSX.Element | null {
  const visible = useOverlayStore((store) => store.visible);
  const [scene, setScene] = useState<geometrySceneResult.OverlaySceneDto | undefined>(undefined);

  useEffect(() => {
    if (!client) {
      return;
    }
    let cancelled = false;
    fetchOverlayScene(client, buildId, page)
      .then((result) => {
        if (!cancelled) {
          setScene(result);
        }
      })
      .catch(() => {
        // No instrumented data for this build/page is the ordinary, honest "nothing to draw"
        // case (`crate::grob::GrobState`'s own "failure is data" policy) — never surfaced as an
        // error to the user, matching `preview/pointclick/pointClickActions.ts`'s own precedent.
        if (!cancelled) {
          setScene(undefined);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [client, buildId, page]);

  const primitives = useMemo(
    () => (scene?.primitives ?? []).filter((primitive) => visible[layerOf(primitive)]),
    [scene, visible],
  );

  if (!viewBox || viewBox.width <= 0 || viewBox.height <= 0 || primitives.length === 0) {
    return null;
  }

  return (
    <svg
      className="lf-geometry-overlay"
      width={width}
      height={height}
      viewBox={`0 0 ${String(viewBox.width)} ${String(viewBox.height)}`}
      aria-hidden="true"
    >
      {primitives.map((primitive, index) => (
        <OverlayPrimitiveShape key={index} primitive={primitive} />
      ))}
    </svg>
  );
}

function OverlayPrimitiveShape({
  primitive,
}: {
  primitive: geometrySceneResult.OverlayPrimitiveDto;
}): React.JSX.Element {
  switch (primitive.kind) {
    case 'extent-box': {
      const x = Math.min(primitive.min.x, primitive.max.x);
      const y = Math.min(primitive.min.y, primitive.max.y);
      const boxWidth = Math.abs(primitive.max.x - primitive.min.x);
      const boxHeight = Math.abs(primitive.max.y - primitive.min.y);
      return (
        <rect
          className="lf-geometry-overlay__extent-box"
          x={x}
          y={y}
          width={boxWidth}
          height={boxHeight}
        />
      );
    }
    case 'reference-point-marker':
      return (
        <circle
          className="lf-geometry-overlay__reference-point"
          cx={primitive.at.x}
          cy={primitive.at.y}
          r={0.15}
        />
      );
    case 'anchor-point':
      return (
        <rect
          className="lf-geometry-overlay__anchor-point"
          x={primitive.at.x - 0.1}
          y={primitive.at.y - 0.1}
          width={0.2}
          height={0.2}
          transform={`rotate(45 ${String(primitive.at.x)} ${String(primitive.at.y)})`}
        />
      );
    case 'parent-relation-line':
      return (
        <line
          className="lf-geometry-overlay__parent-relation"
          x1={primitive.from.x}
          y1={primitive.from.y}
          x2={primitive.to.x}
          y2={primitive.to.y}
        />
      );
    case 'skyline-outline': {
      // Each building is its own disconnected segment (`groblens::geometry::Skyline`'s own doc:
      // a gap between buildings means "no obstruction here", never a fabricated slope across it).
      // A single `<polyline>` through every building's endpoints in array order would draw a
      // diagonal line straight across every such gap instead of leaving it empty — harmless for
      // one grob's own tiny 1-2-building skyline (barely visible), but exactly the "zigzag mess"
      // a real, multi-building system-wide skyline (`crates/lilybridge/src/grob.rs::
      // build_skyline_primitives`) makes obvious: one `M`ove-then-`L`ine pair per building, never
      // joined to its neighbour, is what actually draws the piecewise-constant outline this data
      // represents.
      const d = primitive.buildings
        .map((building) =>
          primitive.axis === 'x'
            ? `M ${String(building.start)},${String(building.height)} L ${String(building.end)},${String(building.height)}`
            : `M ${String(building.height)},${String(building.start)} L ${String(building.height)},${String(building.end)}`,
        )
        .join(' ');
      return <path className="lf-geometry-overlay__skyline" d={d} />;
    }
  }
}
