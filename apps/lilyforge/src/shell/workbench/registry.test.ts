// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import en from '../../i18n/locales/en/translation.json' with { type: 'json' };
import itLocale from '../../i18n/locales/it/translation.json' with { type: 'json' };
import { WORKBENCH_GROUPS, WORKBENCH_PANELS, WORKBENCH_PANELS_BY_ID } from './registry.js';
import { DEFAULT_PANEL_LAYOUT, DEFAULT_PANEL_LAYOUT_BY_ID, DEFERRED_PANEL_PLACEMENTS } from './layout.js';

function resolvesKey(locale: unknown, key: string): boolean {
  const segments = key.split('.');
  let node: unknown = locale;
  for (const segment of segments) {
    if (typeof node !== 'object' || node === null || !(segment in node)) {
      return false;
    }
    node = (node as Record<string, unknown>)[segment];
  }
  return typeof node === 'string' && node.length > 0;
}

describe('WORKBENCH_PANELS', () => {
  it('has no duplicate panel ids', () => {
    const ids = WORKBENCH_PANELS.map((panel) => panel.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('has no duplicate command ids', () => {
    const commandIds = WORKBENCH_PANELS.map((panel) => panel.commandId);
    expect(new Set(commandIds).size).toBe(commandIds.length);
  });

  it('every commandId follows the workbench.focusPanel.<id> pattern', () => {
    for (const panel of WORKBENCH_PANELS) {
      expect(panel.commandId).toBe(`workbench.focusPanel.${panel.id}`);
    }
  });

  it.each(WORKBENCH_PANELS)('$id.titleKey resolves in both en and it', (panel) => {
    expect(resolvesKey(en, panel.titleKey), `en is missing ${panel.titleKey}`).toBe(true);
    expect(resolvesKey(itLocale, panel.titleKey), `it is missing ${panel.titleKey}`).toBe(true);
  });

  it('every panel belongs to a group NavRail actually renders', () => {
    const groupIds = new Set(WORKBENCH_GROUPS.map((group) => group.id));
    for (const panel of WORKBENCH_PANELS) {
      expect(groupIds.has(panel.group), `${panel.id} references an unknown group ${panel.group}`).toBe(true);
    }
  });

  it('WORKBENCH_PANELS_BY_ID is a complete, matching lookup of WORKBENCH_PANELS', () => {
    expect(Object.keys(WORKBENCH_PANELS_BY_ID).sort()).toEqual(
      WORKBENCH_PANELS.map((panel) => panel.id).sort(),
    );
    for (const panel of WORKBENCH_PANELS) {
      expect(WORKBENCH_PANELS_BY_ID[panel.id]).toBe(panel);
    }
  });
});

describe('WORKBENCH_GROUPS', () => {
  it.each(WORKBENCH_GROUPS)('$id.titleKey resolves in both en and it', (group) => {
    expect(resolvesKey(en, group.titleKey), `en is missing ${group.titleKey}`).toBe(true);
    expect(resolvesKey(itLocale, group.titleKey), `it is missing ${group.titleKey}`).toBe(true);
  });
});

describe('DEFAULT_PANEL_LAYOUT', () => {
  it('together with the deferred table, places exactly the panels WORKBENCH_PANELS declares', () => {
    const layoutIds = [...DEFAULT_PANEL_LAYOUT, ...DEFERRED_PANEL_PLACEMENTS]
      .map((placement) => placement.id)
      .sort();
    const registryIds = WORKBENCH_PANELS.map((panel) => panel.id).sort();
    expect(layoutIds).toEqual(registryIds);
  });

  it('opens no panel twice — the startup and deferred tables are disjoint', () => {
    const startup = new Set(DEFAULT_PANEL_LAYOUT.map((placement) => placement.id));
    for (const placement of DEFERRED_PANEL_PLACEMENTS) {
      expect(startup.has(placement.id), `${placement.id} is in both tables`).toBe(false);
    }
  });

  // The invariant that makes a deferred panel reopenable *on its own*: whatever it docks against
  // has to be something a fresh session always creates, not a sibling that may itself be closed.
  it('every deferred placement references a panel the startup layout always creates', () => {
    const startup = new Set<string>(DEFAULT_PANEL_LAYOUT.map((placement) => placement.id));
    for (const placement of DEFERRED_PANEL_PLACEMENTS) {
      const referencePanel = placement.position && 'referencePanel' in placement.position
        ? placement.position.referencePanel
        : undefined;
      expect(typeof referencePanel, `${placement.id} has no referencePanel`).toBe('string');
      expect(
        typeof referencePanel === 'string' && startup.has(referencePanel),
        `${placement.id} references a panel the startup layout does not create`,
      ).toBe(true);
    }
  });

  it('every position.referencePanel names a panel placed earlier in the same table', () => {
    const placedSoFar = new Set<string>();
    for (const placement of DEFAULT_PANEL_LAYOUT) {
      const referencePanel = placement.position && 'referencePanel' in placement.position
        ? placement.position.referencePanel
        : undefined;
      if (typeof referencePanel === 'string') {
        expect(placedSoFar.has(referencePanel), `${placement.id} references ${referencePanel} before it exists`).toBe(
          true,
        );
      }
      placedSoFar.add(placement.id);
    }
  });

  it('DEFAULT_PANEL_LAYOUT_BY_ID covers both tables — every panel stays reopenable', () => {
    expect(Object.keys(DEFAULT_PANEL_LAYOUT_BY_ID).sort()).toEqual(
      [...DEFAULT_PANEL_LAYOUT, ...DEFERRED_PANEL_PLACEMENTS].map((placement) => placement.id).sort(),
    );
  });
});
