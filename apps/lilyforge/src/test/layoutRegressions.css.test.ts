// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

/**
 * Regression coverage for two real
 * live-app defects, both fixed — jsdom has no layout
 * engine, so neither can be proven by rendering; both are provable, exactly as
 * `design-system/tokens/contrast.test.ts` already proves colour contrast, by reading the actual
 * `.css` file a browser loads and asserting the fixed rule is still there. A future refactor that
 * silently drops either rule fails this test before it ever needs a screenshot to be noticed.
 */

const srcDir = join(dirname(fileURLToPath(import.meta.url)), '..');

function readCss(relativePath: string): string {
  return readFileSync(join(srcDir, relativePath), 'utf8');
}

function ruleBody(css: string, selector: string): string {
  const pattern = new RegExp(`${selector.replace(/[.#]/g, '\\$&')}\\s*{([^}]*)}`);
  const match = pattern.exec(css);
  if (!match?.[1]) {
    throw new Error(`could not find ${selector} in the given CSS`);
  }
  return match[1];
}

describe('editor area non-sliver fix', () => {
  it('.lf-editor-group still claims flex: 1, not the default flex: 0 1 auto', () => {
    const css = readCss('editor/tabs/EditorGroup.css');
    const body = ruleBody(css, '.lf-editor-group');
    expect(body).toMatch(/flex:\s*1\s*;/);
  });
});

describe('preview page-centring fix', () => {
  it('.lf-preview-pages__page-slot still centres by translating -50% of its own box, not a fixed offset', () => {
    // The centring math only works when this element has a real (non-zero) width to translate a
    // percentage of — `PreviewPages.tsx` supplies that as an inline `width` on every render (this
    // file's own comment above the selector explains why it cannot be a static CSS value). What a
    // static CSS test *can* still prove is that the positioning mechanism itself — `left: 50%` +
    // `translate: -50% 0`, not a fixed-pixel left-anchor — has not been reverted.
    const css = readCss('preview/pages/PreviewPages.css');
    const body = ruleBody(css, '.lf-preview-pages__page-slot');
    expect(body).toMatch(/position:\s*absolute\s*;/);
    expect(body).toMatch(/left:\s*50%\s*;/);
    expect(body).toMatch(/translate:\s*-50%\s+0\s*;/);
  });
});
