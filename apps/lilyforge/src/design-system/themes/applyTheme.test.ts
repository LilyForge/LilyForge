// SPDX-License-Identifier: GPL-3.0-or-later

import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';

import { applyTheme } from './applyTheme.js';

afterEach(() => {
  document.documentElement.removeAttribute('style');
  document.documentElement.removeAttribute('data-theme');
  document.documentElement.removeAttribute('data-installed-theme');
});

describe('applyTheme', () => {
  it('sets the base and layers an installed theme over it', () => {
    applyTheme('dark', { id: 'nord/dark', properties: { '--color-accent': '#88c0d0', '--shadow-color': '#00000080' } });
    const root = document.documentElement;
    expect(root.dataset.theme).toBe('dark');
    expect(root.dataset.installedTheme).toBe('nord/dark');
    expect(root.style.getPropertyValue('--color-accent')).toBe('#88c0d0');
    expect(root.style.getPropertyValue('--shadow-color')).toBe('#00000080');
  });

  it("removes the previous theme's colours and nothing else", () => {
    const root = document.documentElement;
    root.style.setProperty('--font-family-editor', 'Menlo');
    applyTheme('dark', { id: 'nord/dark', properties: { '--color-accent': '#88c0d0' } });
    applyTheme('light', { id: 'solar/light', properties: { '--color-border': '#cccccc' } });
    expect(root.style.getPropertyValue('--color-accent')).toBe('');
    expect(root.style.getPropertyValue('--color-border')).toBe('#cccccc');

    applyTheme('light', undefined);
    expect(root.style.getPropertyValue('--color-border')).toBe('');
    expect(root.dataset.installedTheme).toBeUndefined();
    expect(root.style.getPropertyValue('--font-family-editor')).toBe('Menlo');
  });

  it('never writes anything but a hex colour to a theme property', () => {
    applyTheme('dark', {
      id: 'bad/one',
      properties: {
        '--color-accent': 'url(https://example.invalid/x.png)',
        '--font-family-mono': '#ffffff',
        '--color-border': '#abcdef',
      },
    });
    const root = document.documentElement;
    expect(root.style.getPropertyValue('--color-accent')).toBe('');
    expect(root.style.getPropertyValue('--font-family-mono')).toBe('');
    expect(root.style.getPropertyValue('--color-border')).toBe('#abcdef');
  });
});

/**
 * The theme file's colour keys are declared in Rust (`crates/lilybridge/src/theme.rs`), the colours
 * themselves in CSS. This holds the two together from the side that can read both: the schema the
 * Rust types generate, and the file a browser actually loads. A token added to the design system
 * without a theme key — or a key left behind by a token that was removed — fails here.
 */
describe('the theme file format', () => {
  const here = dirname(fileURLToPath(import.meta.url));
  const schema = JSON.parse(
    readFileSync(join(here, '../../../../../crates/lilybridge/schemas/theme-file.json'), 'utf8'),
  ) as { $defs: { ThemeColors: { properties: Record<string, unknown> } } };

  function declaredTokens(theme: string): string[] {
    const css = readFileSync(join(here, `${theme}.css`), 'utf8');
    const block = /:root\[data-theme='[^']+'\]\s*{([^}]*)}/.exec(css)?.[1] ?? '';
    return [...block.matchAll(/(--[a-z0-9-]+):/g)].map((match) => match[1] ?? '').sort();
  }

  it.each(['light', 'dark', 'high-contrast'])('can set every colour token the %s theme declares, and no other', (theme) => {
    const keys = Object.keys(schema.$defs.ThemeColors.properties)
      .map((key) => (key === 'shadow-color' ? '--shadow-color' : `--color-${key}`))
      .sort();
    expect(keys).toEqual(declaredTokens(theme));
  });
});
