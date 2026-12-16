// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The Settings dialog with a project open (`src/test/harness/scenarios.ts`'s `settings` scenario):
 * the Appearance category as it opens, and the Editor category with the font picker, in both
 * themes.
 */
test.describe('settings dialog', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`${theme} theme`, async ({ page }) => {
      await gotoScenario(page, { scenario: 'settings', theme });
      const dialog = page.getByRole('dialog', { name: 'Settings' });
      await expect(dialog.getByRole('heading', { name: 'Appearance' })).toBeVisible();
      await expect(dialog).toHaveScreenshot(`settings-appearance-${theme}.png`);

      await dialog.getByRole('navigation').getByRole('button', { name: /^Editor/ }).click();
      await expect(dialog.getByRole('listbox', { name: 'Font' }).getByRole('option', { name: /Menlo/ })).toBeVisible();
      await expect(dialog).toHaveScreenshot(`settings-editor-${theme}.png`);
    });
  }
});
