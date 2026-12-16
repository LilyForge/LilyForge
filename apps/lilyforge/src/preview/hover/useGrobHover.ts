// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The preview's hover card: rest the pointer on a grob, and after `dwell.ts`'s delay the grob
 * under it is named in a small card, with its box highlighted on the page.
 *
 * The question asked is the context menu's own (`contextmenu/PreviewContextMenu.tsx`): the point
 * the pointer names, converted by the browser (`contextmenu/svgUserPoint.ts`), sent to
 * `grob/hit-test` against the build the preview is showing. Only the first hit is shown — the
 * backend ranks the smallest box containing the point first (`groblens::query::SpatialIndex::
 * hit_test`), which is the grob actually under the pointer rather than the staff around it. The
 * box drawn is the one the backend matched it by; nothing about either is decided here.
 *
 * A build with no instrumented manifest answers every hit-test empty, and an empty answer shows
 * nothing at all — no card prompting a rebuild on every pause; the panels and the context menu
 * already say how to get grob data.
 */

import { useCallback, useEffect, useRef, useState } from 'react';
import type { BridgeClient } from '../../bridge/client.js';
import { hitTestGrobHits, type GrobHit } from '../../grob/grobActions.js';
import { log } from '../../log.js';
import { svgUserPointAt } from '../contextmenu/svgUserPoint.js';
import { DwellTracker } from './dwell.js';

/**
 * The hit-test radius, in staff spaces — half the context menu's. The menu lists every grob near
 * a press; the card names one, so the net is tighter, and resting on blank paper a little way
 * from a note shows nothing rather than that note.
 */
export const HOVER_HIT_RADIUS = 0.5;

/** Where the pointer is resting: which page, that page's own SVG root, and the client point. */
export interface GrobHoverTarget {
  artifactIndex: number;
  root: SVGSVGElement;
  clientX: number;
  clientY: number;
}

/** A card being shown: where, and every hit at that point (the first is the one named). */
export interface GrobHover {
  artifactIndex: number;
  clientX: number;
  clientY: number;
  hits: readonly GrobHit[];
}

export interface UseGrobHoverOptions {
  client: BridgeClient | undefined;
  buildId: string;
  /** The real, 1-based page number `grob/hit-test` indexes by, for a page's `artifactIndex`. */
  pageOf: (artifactIndex: number) => number;
  /** Off while the user has switched the card off, or while a context menu is open. */
  enabled: boolean;
}

export interface UseGrobHoverResult {
  hover: GrobHover | null;
  /** Every pointer move over a page. */
  move: (target: GrobHoverTarget) => void;
  /** Hide the card and forget the resting point: the pointer left, pressed, or the view moved. */
  dismiss: () => void;
}

export function useGrobHover({
  client,
  buildId,
  pageOf,
  enabled,
}: UseGrobHoverOptions): UseGrobHoverResult {
  const [shown, setShown] = useState<(GrobHover & { buildId: string }) | null>(null);

  // The tracker outlives renders, so what it calls reads the latest options through a ref.
  const optionsRef = useRef({ client, buildId, pageOf, enabled });
  useEffect(() => {
    optionsRef.current = { client, buildId, pageOf, enabled };
  });

  /** Bumped by every hide, so an answer arriving after the pointer moved on is dropped. */
  const requestRef = useRef(0);

  // Created once the hook mounts and dropped (its pending wait with it) when it unmounts; only
  // ever touched from event handlers and effects, never during render.
  const trackerRef = useRef<DwellTracker<GrobHoverTarget> | null>(null);
  useEffect(() => {
    const tracker = new DwellTracker<GrobHoverTarget>({
      onMoveAway: () => {
        requestRef.current += 1;
        setShown(null);
      },
      onDwell: (target) => {
        const current = optionsRef.current;
        if (!current.enabled || !current.client) {
          return;
        }
        const point = svgUserPointAt(target.root, target.clientX, target.clientY);
        if (!point) {
          return;
        }
        requestRef.current += 1;
        const request = requestRef.current;
        hitTestGrobHits(
          current.client,
          current.buildId,
          current.pageOf(target.artifactIndex),
          point,
          HOVER_HIT_RADIUS,
        )
          .then((hits) => {
            if (request === requestRef.current && hits.length > 0) {
              setShown({
                buildId: current.buildId,
                artifactIndex: target.artifactIndex,
                clientX: target.clientX,
                clientY: target.clientY,
                hits,
              });
            }
          })
          .catch((error: unknown) => {
            // A card that does not appear is not worth interrupting the musician for — the same
            // policy the context menu applies to the same request failing.
            log.warn('preview-hover', 'grob/hit-test failed', error);
          });
      },
    });
    trackerRef.current = tracker;
    return () => {
      tracker.cancel();
      trackerRef.current = null;
    };
  }, []);

  const move = useCallback((target: GrobHoverTarget) => {
    trackerRef.current?.move(target);
  }, []);

  const dismiss = useCallback(() => {
    trackerRef.current?.cancel();
    requestRef.current += 1;
    setShown(null);
  }, []);

  // A card names a grob of one build, and only while cards are on: derived here rather than
  // cleared by an effect, so neither a rebuild nor the switch can leave a stale card up.
  const hover = shown && enabled && shown.buildId === buildId ? shown : null;

  return { hover, move, dismiss };
}
