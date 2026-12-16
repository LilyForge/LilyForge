// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { contrastRatio, parseHex } from './contrast.js';
import { TEXT_PAIRS, UI_PAIRS } from './contrastPairs.js';

/**
 * "each [theme] verified against WCAG contrast requirements as a real, automated check
 * (not a manual eyeball)". This parses each theme's own `.css` file — the file a browser actually
 * loads — rather than a hand-kept mirror of its colours, so there is exactly one place a token
 * value lives and this test can drift from.
 */

const themesDir = join(dirname(fileURLToPath(import.meta.url)), '..', 'themes');

function tokensOf(theme: string): Map<string, string> {
  const css = readFileSync(join(themesDir, `${theme}.css`), 'utf8');
  // Only the `:root[data-theme='...']` block, not the `@media (prefers-color-scheme)` fallback
  // duplicate beneath it — both declare the same values, so checking one is checking both.
  const block = /:root\[data-theme='[^']+'\]\s*{([^}]*)}/.exec(css);
  if (!block?.[1]) {
    throw new Error(`could not find the :root[data-theme] block in ${theme}.css`);
  }
  const tokens = new Map<string, string>();
  for (const match of block[1].matchAll(/--([a-z0-9-]+):\s*(#[0-9a-fA-F]{3,6})\s*;/g)) {
    const [, name, value] = match;
    if (name && value) {
      tokens.set(name, value);
    }
  }
  return tokens;
}

describe.each(['light', 'dark', 'high-contrast'])('the %s theme', (theme) => {
  const tokens = tokensOf(theme);

  it.each([...TEXT_PAIRS, ...UI_PAIRS])(
    '$foreground on $background clears $threshold:1',
    ({ foreground, background, threshold }) => {
      const fgHex = tokens.get(foreground);
      const bgHex = tokens.get(background);
      expect(fgHex, `${theme}.css defines --${foreground}`).toBeDefined();
      expect(bgHex, `${theme}.css defines --${background}`).toBeDefined();
      if (fgHex === undefined || bgHex === undefined) {
        return;
      }

      const ratio = contrastRatio(parseHex(fgHex), parseHex(bgHex));
      expect(
        ratio,
        `--${foreground} (${fgHex}) on --${background} (${bgHex}) in ${theme}: ${ratio.toFixed(2)}:1`,
      ).toBeGreaterThanOrEqual(threshold);
    },
  );
});
