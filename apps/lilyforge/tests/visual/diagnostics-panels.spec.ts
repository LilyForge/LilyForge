// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The bottom dock's two panels with real content in them (`scenarios.ts`'s `diagnostics`
 * scenario): a finished build's log, and the problems it produced.
 *
 * These are the densest surfaces the application has, and until this spec existed neither had ever
 * been screenshotted with anything in it. That is not a hypothetical gap — it is why the Output
 * panel shipped rendering 246px of log inside a 189px dock group, with the overflow neither
 * scrollable nor reachable by any means.
 */
test.describe('diagnostics panels', () => {
  test('build log', async ({ page }) => {
    await gotoScenario(page, { scenario: 'diagnostics', theme: 'dark' });
    await expect(page).toHaveScreenshot('diagnostics-output-dark.png');
  });

  test('problems list', async ({ page }) => {
    await gotoScenario(page, { scenario: 'diagnostics', theme: 'dark' });
    // Problems is a dock panel of its own now, so this is the dockview tab.
    await page.getByRole('tab', { name: 'Problems' }).click();
    await expect(page).toHaveScreenshot('diagnostics-problems-dark.png');
  });
});
