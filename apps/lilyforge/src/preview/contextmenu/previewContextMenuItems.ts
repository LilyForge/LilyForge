// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which entries the preview's context menu offers, for a given (already answered) hit-test — the
 * assembly step kept apart from `PreviewContextMenu.tsx` so it is testable without a bridge, a
 * popover or a DOM, the same way `overlay/legend`'s own list-building is.
 *
 * Nothing here decides anything about a grob: the hits arrive already ranked by
 * `groblens::query::SpatialIndex::hit_test` (nearest-first) and are offered in exactly that
 * order, never re-sorted, re-filtered or re-classified in TypeScript
 * (`docs/adr/0004-logic-in-rust.md`). The one number this module owns is how many of them a menu
 * shows at once, which is presentation: a pointer press near a note legitimately lands inside
 * the extents of every enclosing grob (the system, the staff, the vertical axis group), so the
 * full list is routinely dozens long and belongs in the Grob Inspector's own table, which this
 * menu's last entry opens.
 */

import type { grobInspect } from '@lilyforge/lilybridge-client';
import type { MenuAction } from '../../design-system/primitives/index.js';
import { grobIdKey, grobIdLabel } from '../../grob/grobId.js';

type GrobIdDto = grobInspect.GrobIdDto;

/** How many hits the menu itself lists — see this module's own doc. */
export const MAX_GROB_ITEMS = 8;

/** The hit-test's state at the moment the menu renders: still in flight, or answered. */
export type HitTestState = { status: 'pending' } | { status: 'answered'; grobs: readonly GrobIdDto[] };

export interface PreviewContextMenuActions {
  /** The click-to-source, offered from the menu instead of a plain left click. */
  goToSource: () => void;
  inspectGrob: (id: GrobIdDto) => void;
  openInspector: () => void;
}

export interface PreviewContextMenuInput {
  /** Whether the press landed inside a `textedit:` anchor at all. */
  hasSource: boolean;
  hitTest: HitTestState;
  /** i18next's `t`, passed in rather than imported: this module is pure. */
  t: (key: string, options?: Record<string, unknown>) => string;
  actions: PreviewContextMenuActions;
}

export function previewContextMenuItems({
  hasSource,
  hitTest,
  t,
  actions,
}: PreviewContextMenuInput): MenuAction[] {
  const items: MenuAction[] = [];

  if (hasSource) {
    items.push({
      id: 'go-to-source',
      label: t('preview.contextMenu.goToSource'),
      onAction: actions.goToSource,
    });
  }

  if (hitTest.status === 'pending') {
    items.push({
      id: 'hit-test-pending',
      label: t('preview.contextMenu.searching'),
      isDisabled: true,
      isSeparatorBefore: items.length > 0,
    });
  } else if (hitTest.grobs.length === 0) {
    // Never an error toast: a build with no instrumented manifest answers `grob/hit-test` with an
    // empty result by design (`crates/lilybridge/src/handlers.rs::handle_grob_hit_test`), and so
    // does a press on genuinely empty paper. Both are the same honest "nothing here", said in the
    // menu itself — with the panel that can fix the first of them one entry below.
    items.push({
      id: 'no-grobs',
      label: t('preview.contextMenu.noGrobs'),
      isDisabled: true,
      isSeparatorBefore: items.length > 0,
    });
  } else {
    for (const [index, id] of hitTest.grobs.slice(0, MAX_GROB_ITEMS).entries()) {
      items.push({
        id: `grob:${grobIdKey(id)}`,
        label: t('preview.contextMenu.inspectGrob', { label: grobIdLabel(id) }),
        onAction: () => {
          actions.inspectGrob(id);
        },
        isSeparatorBefore: index === 0 && items.length > 0,
      });
    }
    const hidden = hitTest.grobs.length - MAX_GROB_ITEMS;
    if (hidden > 0) {
      items.push({
        id: 'more-grobs',
        label: t('preview.contextMenu.moreGrobs', { count: hidden }),
        isDisabled: true,
      });
    }
  }

  items.push({
    id: 'open-inspector',
    label: t('preview.contextMenu.openInspector'),
    onAction: actions.openInspector,
    isSeparatorBefore: true,
  });

  return items;
}
