// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The populated workbench (`src/test/harness/scenarios.ts`'s `project` scenario): a project open,
 * a file tree, two editor tabs on real Monaco models, and a finished build with diagnostics.
 *
 * This is the scenario the other five do not cover. Screenshotting only empty states meant the
 * file tree, the editor's own chrome and the problems list were never in visual regression at
 * all — they were the least-reviewed surfaces in the application and looked it.
 */
test.describe('project workbench', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`${theme} theme`, async ({ page }) => {
      await gotoScenario(page, { scenario: 'project', theme });
      await expect(page).toHaveScreenshot(`project-workbench-${theme}.png`, { fullPage: false });
    });
  }
});
