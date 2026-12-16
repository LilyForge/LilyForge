// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The score preview's context menu: the
 * direct link from a grob on the page to the Grob Inspector that the workflow the design spells out —
 * "preview → select grob → see selection in Grob Inspector" — previously had no pointer entry
 * point for at all. Left click keeps doing exactly what it always did (jump to source);
 * right click asks `grob/hit-test` what is under the pointer and offers each hit.
 *
 * # Why `grob/hit-test`, and not the anchor the click already resolves
 *
 * A `textedit:` anchor names *source*, not a grob: one anchor covers every grob a note produced
 * (its notehead, stem, accidental, beam), and plenty of grobs — a system, a barline — have no
 * anchor at all. `grob/hit-test` answers the question actually being asked ("which grobs are
 * here?") against `groblens`' own spatial index, ranked nearest-first, and this menu offers that
 * ranking unchanged. Both are shown when both exist: the anchor-backed "go to source" entry, and
 * the hits.
 *
 * # Which build is hit-tested
 *
 * The one the preview is showing. `grob/hit-test` answers an empty list for a build with no
 * instrumented manifest, by design (`crates/lilybridge/src/handlers.rs::handle_grob_hit_test`),
 * so an ordinary build simply offers no grob entries and the menu says so, with "Open Grob
 * Inspector" — the panel that owns "Rebuild with Inspection" (one presentation of that
 * condition, not a new one per surface) — one entry below.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { grobInspect } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import type { LspClient } from '../../editor/lsp/LspClient.js';
import { ContextMenu } from '../../design-system/primitives/index.js';
import { hitTestGrobs } from '../../grob/grobActions.js';
import { revealGrobInInspector } from '../../grob-inspector/revealGrobInInspector.js';
import { focusWorkbenchPanel } from '../../shell/workbench/actions.js';
import { log } from '../../log.js';
import { openRegionAtSource } from '../pointclick/pointClickActions.js';
import type { PreviewContextTarget } from './previewContextTarget.js';
import { previewContextMenuItems, type HitTestState } from './previewContextMenuItems.js';

/**
 * The hit-test radius, in the SVG user units `svgUserPoint.ts` produces — which are staff spaces
 * (`crates/groblens/src/overlay/primitive.rs`: "the two coincide 1:1"), so this is one staff
 * space, the gap between two adjacent staff lines. `groblens::query::SpatialIndex::hit_test`'s
 * own doc asks for exactly this kind of value: "a point on a page is rarely exactly on a hairline
 * stem; a small radius is the practical reality of clicking near, not on, a glyph." Measured
 * against a grob's bounding box, not its centre, so every grob actually under the pointer is
 * already at distance zero and this radius only widens the net to near misses.
 */
const HIT_TEST_RADIUS = 1;

export interface PreviewContextMenuProps {
  /** The press that opened it, or `null` for "closed". */
  target: PreviewContextTarget | null;
  /** `target`'s page, as the real 1-based page number `grob/hit-test` indexes by — the same one
   * `overlay/GeometryOverlayLayer.tsx` is given (`PreviewPages.tsx` owns the mapping). */
  page: number;
  buildId: string;
  client: BridgeClient | undefined;
  lsp: LspClient | undefined;
  projectRoot: string | undefined;
  groupId: string;
  onClose: () => void;
}

export function PreviewContextMenu({
  target,
  page,
  buildId,
  client,
  lsp,
  projectRoot,
  groupId,
  onClose,
}: PreviewContextMenuProps): React.JSX.Element {
  const { t } = useTranslation();
  // The last *answered* hit-test, together with the target it answered for — never a
  // `setHitTest('pending')` written synchronously from the effect below, which
  // `eslint-plugin-react-hooks`' `set-state-in-effect` rule correctly flags as a cascading
  // render. "Pending" is derived instead, exactly as `pages/PreviewPage.tsx` derives its own
  // loading state from "the last completed fetch was for a different artifact."
  const [answered, setAnswered] = useState<{
    target: PreviewContextTarget;
    grobs: readonly grobInspect.GrobIdDto[];
  } | null>(null);

  /** The `element-index` this press can jump to source with, or `null` when it landed outside
   * every `textedit:` anchor. */
  const sourceElementIndex = target?.elementIndex ?? null;

  const hitTest = useMemo<HitTestState>(() => {
    if (answered?.target === target) {
      return { status: 'answered', grobs: answered.grobs };
    }
    if (!target?.point || !client) {
      // Nothing will ever be asked for this target — see the effect below.
      return { status: 'answered', grobs: [] };
    }
    return { status: 'pending' };
  }, [answered, target, client]);

  useEffect(() => {
    const point = target?.point;
    if (!target || !point || !client) {
      // No point to test (`svgUserPoint.ts`'s documented `null`), or no bridge: the menu still
      // offers its source-anchored and panel-opening entries, with no grob entries.
      return;
    }
    let cancelled = false;
    hitTestGrobs(client, buildId, page, point, HIT_TEST_RADIUS)
      .then((grobs) => {
        if (!cancelled) {
          setAnswered({ target, grobs });
        }
      })
      .catch((error: unknown) => {
        // Degrade to "nothing here", never an error toast — the same policy
        // `pointclick/usePointClickSync.ts` applies to a failed `pointclick/at-source`: a menu
        // that lists no grobs is not worth interrupting the musician for.
        log.warn('preview-contextmenu', 'grob/hit-test failed', error);
        if (!cancelled) {
          setAnswered({ target, grobs: [] });
        }
      });
    return () => {
      cancelled = true;
    };
  }, [target, client, buildId, page]);

  const inspectGrob = (id: grobInspect.GrobIdDto): void => {
    if (!client) {
      return;
    }
    revealGrobInInspector(client, buildId, id).catch((error: unknown) => {
      log.warn('preview-contextmenu', 'revealing a grob in the Inspector failed', error);
    });
  };

  const goToSource = (): void => {
    if (!client || !lsp || !projectRoot || !target || sourceElementIndex === null) {
      return;
    }
    openRegionAtSource(
      client,
      lsp,
      projectRoot,
      buildId,
      { 'artifact-index': target.artifactIndex, 'element-index': sourceElementIndex },
      groupId,
    ).catch((error: unknown) => {
      log.warn('preview-contextmenu', 'click-to-source failed', error);
    });
  };

  const items = previewContextMenuItems({
    hasSource: sourceElementIndex !== null,
    hitTest,
    t,
    actions: {
      goToSource,
      inspectGrob,
      openInspector: () => {
        focusWorkbenchPanel('grobInspector');
      },
    },
  });

  return (
    <ContextMenu
      label={t('preview.contextMenu.label')}
      items={items}
      position={target ? { clientX: target.clientX, clientY: target.clientY } : null}
      onClose={onClose}
    />
  );
}
