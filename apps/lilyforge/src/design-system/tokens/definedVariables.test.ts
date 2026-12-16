// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Every custom property a stylesheet reads must be one a stylesheet defines. A `var()` naming
 * nothing fails silently: the declaration is dropped, or its literal fallback is used in every
 * theme, and neither shows up until someone looks at the right surface in the right state.
 */

import { readdirSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

const source = join(dirname(fileURLToPath(import.meta.url)), '../..');

/** Set at run time by a library, so no stylesheet here declares them: `react-aria-components`'
 * tree depth and select trigger width, and dockview's own theme variables. */
const PROVIDED_ELSEWHERE = /^--(tree-item-level|trigger-width|dv-.*)$/;

const stylesheets = readdirSync(source, { recursive: true, encoding: 'utf8' })
  .filter((path) => path.endsWith('.css'))
  .map((path) => ({ path, text: readFileSync(join(source, path), 'utf8') }));

describe('stylesheet custom properties', () => {
  it('reads only properties that are defined somewhere', () => {
    const defined = new Set(
      stylesheets.flatMap(({ text }) =>
        [...text.matchAll(/(--[a-z0-9-]+)\s*:/g)].map((match) => match[1]),
      ),
    );
    const undefinedReads = stylesheets.flatMap(({ path, text }) =>
      [...text.matchAll(/var\(\s*(--[a-z0-9-]+)/g)]
        .map((match) => match[1] ?? '')
        .filter((name) => !defined.has(name) && !PROVIDED_ELSEWHERE.test(name))
        .map((name) => `${path}: ${name}`),
    );
    expect(undefinedReads).toEqual([]);
  });
});
