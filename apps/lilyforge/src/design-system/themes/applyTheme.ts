// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Put a theme on the document root: the built-in one as `data-theme`, which every rule in
 * `./*.css` selects on, and an installed one's colours over it as inline custom properties
 * (`docs/THEMES.md`).
 *
 * Inline properties on the root win over the `:root[data-theme='…']` rules by specificity, so an
 * installed theme needs no stylesheet of its own and a property it leaves out simply shows its
 * base's value. Monaco reads the same properties through `getComputedStyle`
 * (`../../editor/monaco/theme.ts`), so the editor follows without knowing installed themes exist.
 */

import type { AppliedInstalledTheme, Theme } from '../../stores/layoutStore.js';

/** The properties a theme may set. Everything else on the root's inline style — an editor font
 * setting, say — is not a theme's to add or remove. */
function isThemeProperty(property: string): boolean {
  return property.startsWith('--color-') || property === '--shadow-color';
}

const HEX = /^#[0-9a-f]{6}([0-9a-f]{2})?$/;

export function applyTheme(theme: Theme, installed: AppliedInstalledTheme | undefined): void {
  const root = document.documentElement;
  root.dataset.theme = theme;

  const stale: string[] = [];
  for (let index = 0; index < root.style.length; index += 1) {
    const property = root.style.item(index);
    if (isThemeProperty(property)) stale.push(property);
  }
  for (const property of stale) root.style.removeProperty(property);

  if (!installed) {
    delete root.dataset.installedTheme;
    return;
  }
  for (const [property, value] of Object.entries(installed.properties)) {
    // The bridge validated these and `parseLayoutState` re-checks a restored copy; this is the last
    // line before the document, so it checks once more rather than trusting either.
    if (isThemeProperty(property) && HEX.test(value)) root.style.setProperty(property, value);
  }
  root.dataset.installedTheme = installed.id;
}
