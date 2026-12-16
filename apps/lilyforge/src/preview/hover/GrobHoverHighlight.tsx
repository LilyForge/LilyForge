// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The hovered grob's box, drawn over its page. Aligned exactly the way
 * `overlay/GeometryOverlayLayer.tsx` is (see that file's own doc): an `<svg>` the same CSS size
 * as the page, its `viewBox` the page's own measured one, so the browser's scaling places the
 * box — no transform computed here. The box itself is `grob/hit-test`'s, already absolute.
 */

import type { grobHitTestResult } from '@lilyforge/lilybridge-client';
import './GrobHoverHighlight.css';

export interface GrobHoverHighlightProps {
  box: grobHitTestResult.RectDto;
  width: number;
  height: number;
  viewBox: { width: number; height: number } | undefined;
}

export function GrobHoverHighlight({
  box,
  width,
  height,
  viewBox,
}: GrobHoverHighlightProps): React.JSX.Element | null {
  if (!viewBox || viewBox.width <= 0 || viewBox.height <= 0) {
    return null;
  }
  return (
    <svg
      className="lf-grob-hover-highlight"
      width={width}
      height={height}
      viewBox={`0 0 ${String(viewBox.width)} ${String(viewBox.height)}`}
      aria-hidden="true"
    >
      <rect
        className="lf-grob-hover-highlight__box"
        x={Math.min(box.min.x, box.max.x)}
        y={Math.min(box.min.y, box.max.y)}
        width={Math.abs(box.max.x - box.min.x)}
        height={Math.abs(box.max.y - box.min.y)}
      />
    </svg>
  );
}
