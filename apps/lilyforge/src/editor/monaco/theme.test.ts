// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { expandShorthandHex, semanticTokenRules } from './theme.js';

const repo = join(dirname(fileURLToPath(import.meta.url)), '../../../../..');

/**
 * Regression coverage for a real crash found by validating on a real desktop:
 * switching to the high-contrast theme threw
 * "Illegal value for token color: #fff" out of `monaco.editor.defineTheme` and took the whole
 * editor down, because WebKit's `getComputedStyle` serialises `--color-text-primary: #ffffff`
 * back out as the 3-digit shorthand `#fff`, which Monaco's own `ColorMap` regex
 * (`^#?([0-9A-Fa-f]{6})([0-9A-Fa-f]{2})?$`) rejects outright.
 */
describe('expandShorthandHex', () => {
  it('expands a 3-digit hex shorthand to 6 digits', () => {
    expect(expandShorthandHex('#fff')).toBe('#ffffff');
    expect(expandShorthandHex('#000')).toBe('#000000');
    expect(expandShorthandHex('#1a2')).toBe('#11aa22');
  });

  it('leaves an already-6-digit hex value unchanged', () => {
    expect(expandShorthandHex('#eef0f2')).toBe('#eef0f2');
  });

  it('leaves an 8-digit hex value (with alpha) unchanged', () => {
    expect(expandShorthandHex('#eef0f2ff')).toBe('#eef0f2ff');
  });

  it('leaves a non-hex value unchanged (rgb()/empty/malformed all fall through as-is)', () => {
    expect(expandShorthandHex('rgb(20 22 26 / 0.16)')).toBe('rgb(20 22 26 / 0.16)');
    expect(expandShorthandHex('')).toBe('');
  });
});

/**
 * Monaco paints a semantic token whose type matches no theme rule in the editor's default
 * foreground, over the grammar's colour — a type added to `lilyls`'s legend without a rule here
 * would silently lose its colour. Read from the legend's source rather than restated, so this
 * fails the moment the two drift.
 */
describe('semanticTokenRules', () => {
  it('has a rule for every semantic token type lilyls advertises', () => {
    const source = readFileSync(join(repo, 'crates/lilyls/src/semtok.rs'), 'utf8');
    const block = /token_types: vec!\[([^\]]*)\]/.exec(source)?.[1] ?? '';
    const advertised = [...block.matchAll(/SemanticTokenType::(?:new\("([^"]+)"\)|([A-Z_]+))/g)].map(
      ([, custom, standard]) => custom ?? standard?.toLowerCase() ?? '',
    );
    expect(advertised.length).toBeGreaterThan(0);
    const ruled = new Set(semanticTokenRules().map((rule) => rule.token));
    for (const type of advertised) {
      expect(ruled, `no theme rule for semantic token type \`${type}\``).toContain(type);
    }
  });
});
