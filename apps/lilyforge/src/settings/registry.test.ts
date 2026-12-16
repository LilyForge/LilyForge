// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The registry and the backend's list of settings cannot drift apart. `APPLIES_WHEN` in
 * `crates/lilybridge/src/config.rs` is the list — a Rust test holds it to every key of the schema —
 * so this test reads it straight from the source and holds the registry to it in both directions.
 */

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

import { CATEGORIES, SETTINGS } from './registry.js';

function backendKeys(): string[] {
  const here = dirname(fileURLToPath(import.meta.url));
  const source = readFileSync(join(here, '../../../../crates/lilybridge/src/config.rs'), 'utf8');
  const table = /pub const APPLIES_WHEN[^=]*=\s*&\[([\s\S]*?)\n\];/.exec(source)?.[1] ?? '';
  return [...table.matchAll(/\("([^"]+)",\s*AppliesWhen::/g)].map((match) => match[1] ?? '');
}

describe('settings registry', () => {
  it('presents every setting the backend knows', () => {
    const keys = backendKeys();
    expect(keys.length).toBeGreaterThan(20);
    const presented = new Set(SETTINGS.map((entry) => entry.key));
    expect(keys.filter((key) => !presented.has(key))).toEqual([]);
  });

  it('presents no setting the backend has dropped, and each one once', () => {
    const keys = new Set(backendKeys());
    expect(SETTINGS.filter((entry) => !keys.has(entry.key)).map((entry) => entry.key)).toEqual([]);
    expect(new Set(SETTINGS.map((entry) => entry.key)).size).toBe(SETTINGS.length);
  });

  it('files every setting under a real category that is not a catch-all', () => {
    const categories = new Set(CATEGORIES.map((category) => category.id));
    for (const entry of SETTINGS) {
      expect(categories.has(entry.category), entry.key).toBe(true);
      expect(['other', 'keybindings']).not.toContain(entry.category);
    }
  });
});
