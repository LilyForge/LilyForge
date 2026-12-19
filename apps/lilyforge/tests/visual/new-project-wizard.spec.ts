// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The new-project wizard (`src/test/harness/scenarios.ts`'s `wizard` scenario): the choice of a
 * starting point, then each step of a custom instrumentation built from the orchestra preset.
 */
test.describe('new-project wizard', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`${theme} theme`, async ({ page }) => {
      await gotoScenario(page, { scenario: 'wizard', theme });
      const dialog = page.getByRole('dialog', { name: 'New project' });
      await expect(dialog.getByRole('radio', { name: /Solo instrument/ })).toBeChecked();
      await expect(dialog).toHaveScreenshot(`wizard-start-${theme}.png`);

      await dialog.getByText('Custom instrumentation').click();
      await dialog.getByRole('button', { name: 'Next' }).click();
      await dialog.getByRole('button', { name: /Start from preset/ }).click();
      await page.getByRole('option', { name: 'Orchestra' }).click();
      await dialog.getByRole('button', { name: /^Oboe/ }).click();
      await expect(dialog).toHaveScreenshot(`wizard-ensemble-${theme}.png`);

      await dialog.getByRole('button', { name: 'Next' }).click();
      await expect(dialog).toHaveScreenshot(`wizard-targets-${theme}.png`);

      await dialog.getByRole('button', { name: 'Next' }).click();
      await expect(dialog.getByLabel('Source of score.ly')).toBeVisible();
      await expect(dialog).toHaveScreenshot(`wizard-review-${theme}.png`);
    });
  }
});
