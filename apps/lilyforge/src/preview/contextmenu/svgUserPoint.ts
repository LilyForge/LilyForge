// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one place a pointer event's client coordinates become a point in the rendered page's own
 * SVG user-unit space — the coordinate space `grob/hit-test` asks for
 * (`crates/lilybridge/src/dto/grob.rs::HitTestParamsDto::point`, "the same SVG-user-unit
 * coordinate space `groblens::overlay::OverlayPrimitive` already carries").
 *
 * # Why this is not the geometry the preview's NFR forbids
 *
 * That NFR forbids *computing* a coordinate, transform or position in TypeScript from raw SVG
 * data — deciding where something is in the score, which is `lilybuild`/`groblens`' job. Nothing
 * of the sort happens here: the transform is asked of the browser, through the element's own
 * `getScreenCTM()` — the identical mechanism the engine itself uses to hit-test a click against
 * that same document, and the same category of presentation-only measurement
 * `preview/pages/PreviewPage.tsx` already takes when it reads the root's own `viewBox.baseVal`
 * for an aspect ratio. No `transform` attribute is read, no path or glyph is examined, and the
 * result is never used to *place* anything: it leaves this module as one query parameter, and
 * the hit-testing itself happens in Rust (`groblens::query::SpatialIndex::hit_test`), over
 * `groblens`' own absolute geometry — never over what the SVG says.
 *
 * The page's user-unit space and `groblens`' staff-space coordinates coincide 1:1, including the
 * Y-down orientation (`crates/groblens/src/overlay/primitive.rs`'s module doc, over
 * `crate::geometry`'s measured chain; `crates/groblens/src/geometry/extent.rs`'s own
 * "SVG's own Y-down" note) — the same correspondence `overlay/GeometryOverlayLayer.tsx` already
 * draws every primitive under, and the reason no conversion of any kind is applied to the result.
 */

/** A point in one page's SVG user-unit space — structurally `grob/hit-test`'s own `PointDto`. */
export interface SvgUserPoint {
  x: number;
  y: number;
}

/**
 * Where `clientX`/`clientY` falls in `root`'s own user-unit space, or `null` when the browser
 * cannot answer — an SVG that is not currently rendered has no screen CTM at all (the
 * documented `null` return), and jsdom implements neither method, so a component test renders
 * without a point rather than throwing. Both are the same honest "no point here" the caller
 * degrades to, never an error: a context menu still offers its source-anchored actions without a
 * point, exactly as `pointClickActions.ts` still resolves nothing for an unattributed region.
 */
export function svgUserPointAt(
  root: SVGSVGElement,
  clientX: number,
  clientY: number,
): SvgUserPoint | null {
  if (typeof root.getScreenCTM !== 'function' || typeof root.createSVGPoint !== 'function') {
    return null;
  }
  const screenCtm = root.getScreenCTM();
  if (!screenCtm) {
    return null;
  }
  const point = root.createSVGPoint();
  point.x = clientX;
  point.y = clientY;
  const inUserUnits = point.matrixTransform(screenCtm.inverse());
  return { x: inUserUnits.x, y: inUserUnits.y };
}
