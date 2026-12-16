// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

test.describe('authoring workbench', () => {
  test('light theme', async ({ page }) => {
    await gotoScenario(page, { scenario: 'authoring', theme: 'light' });
    await expect(page).toHaveScreenshot('authoring-workbench-light.png', { fullPage: true });
  });

  test('dark theme', async ({ page }) => {
    await gotoScenario(page, { scenario: 'authoring', theme: 'dark' });
    await expect(page).toHaveScreenshot('authoring-workbench-dark.png', { fullPage: true });
  });
});
