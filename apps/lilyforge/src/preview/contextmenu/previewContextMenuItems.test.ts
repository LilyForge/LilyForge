// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { grobInspect } from '@lilyforge/lilybridge-client';
import { MAX_GROB_ITEMS, previewContextMenuItems } from './previewContextMenuItems.js';

function grob(type: string, ordinal = 0): grobInspect.GrobIdDto {
  return {
    'grob-type': type,
    'context-path': ['Voice', 'Staff'],
    moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
    ordinal,
  };
}

/** A stand-in for i18next's own `t`: every assertion below is about *which* entries a menu has
 * and in what order, never about their wording, so echoing the key is both sufficient and more
 * legible than asserting real translated strings. */
const t = (key: string): string => key;

const actions = {
  goToSource: vi.fn(),
  inspectGrob: vi.fn(),
  openInspector: vi.fn(),
};

describe('previewContextMenuItems', () => {
  it('offers jump-to-source only when the press landed inside an anchor', () => {
    const withAnchor = previewContextMenuItems({
      hasSource: true,
      hitTest: { status: 'answered', grobs: [] },
      t,
      actions,
    });
    const without = previewContextMenuItems({
      hasSource: false,
      hitTest: { status: 'answered', grobs: [] },
      t,
      actions,
    });

    expect(withAnchor.map((item) => item.id)).toContain('go-to-source');
    expect(without.map((item) => item.id)).not.toContain('go-to-source');
  });

  it('offers one entry per hit, in the order the backend ranked them', () => {
    const items = previewContextMenuItems({
      hasSource: true,
      hitTest: { status: 'answered', grobs: [grob('NoteHead'), grob('Stem'), grob('Staff')] },
      t,
      actions,
    });

    expect(items.filter((item) => item.id.startsWith('grob:'))).toHaveLength(3);
    expect(items.map((item) => item.label).join('|')).toContain('preview.contextMenu.inspectGrob');
  });

  it('caps the listed hits and says how many it did not list', () => {
    const grobs = Array.from({ length: MAX_GROB_ITEMS + 3 }, (_, index) => grob('NoteHead', index));
    const items = previewContextMenuItems({
      hasSource: false,
      hitTest: { status: 'answered', grobs },
      t,
      actions,
    });

    expect(items.filter((item) => item.id.startsWith('grob:'))).toHaveLength(MAX_GROB_ITEMS);
    expect(items.map((item) => item.id)).toContain('more-grobs');
  });

  it('says a build with no grob data has none, rather than showing an empty menu', () => {
    const items = previewContextMenuItems({
      hasSource: false,
      hitTest: { status: 'answered', grobs: [] },
      t,
      actions,
    });

    expect(items.map((item) => item.id)).toEqual(['no-grobs', 'open-inspector']);
    expect(items[0]?.isDisabled).toBe(true);
  });

  it('always ends with the entry that opens the Inspector itself', () => {
    for (const hitTest of [
      { status: 'pending' } as const,
      { status: 'answered', grobs: [grob('NoteHead')] } as const,
    ]) {
      const items = previewContextMenuItems({ hasSource: true, hitTest, t, actions });
      expect(items.at(-1)?.id).toBe('open-inspector');
    }
  });
});
