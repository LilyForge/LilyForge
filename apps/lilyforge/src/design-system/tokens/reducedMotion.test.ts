// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';

/**
 * "every animation ... respects the platform's
 * reduced-motion preference." Parses `tokens.css` itself — the file a browser actually loads —
 * rather than a hand-kept mirror of it, matching `contrast.test.ts`'s own established pattern for
 * exactly this reason.
 */

const tokensPath = join(dirname(fileURLToPath(import.meta.url)), 'tokens.css');
const css = readFileSync(tokensPath, 'utf8');

describe('prefers-reduced-motion', () => {
  it('has a @media (prefers-reduced-motion: reduce) block', () => {
    expect(css).toMatch(/@media\s*\(prefers-reduced-motion:\s*reduce\)/);
  });

  it('collapses both motion-duration tokens inside that block, so every consumer of them is covered by one fix', () => {
    const block = /@media\s*\(prefers-reduced-motion:\s*reduce\)\s*{([\s\S]*)}\s*$/.exec(css);
    expect(block?.[1]).toBeDefined();
    const body = block?.[1] ?? '';
    expect(body).toMatch(/--duration-fast:\s*0\.01ms/);
    expect(body).toMatch(/--duration-normal:\s*0\.01ms/);
    // Not a flat `0s`/`0ms`: some transition-end listeners never fire for a zero-duration
    // transition, which would leave state stuck mid-transition rather than settled.
    expect(body).not.toMatch(/--duration-(fast|normal):\s*0(ms|s)?\s*;/);
  });

  it('every duration token every component actually reads is one of the two collapsed above', () => {
    // `tokens.css`'s own "Motion" section declares exactly these two duration tokens — if a third
    // one is ever added there without also being added to the reduced-motion block, this fails
    // rather than silently leaving a new animation un-covered.
    const declared = Array.from(css.matchAll(/--(duration-[a-z]+):\s*\d/g)).map((m) => m[1]);
    expect(new Set(declared)).toEqual(new Set(['duration-fast', 'duration-normal']));
  });
});
