// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * Same honest scope note as `inspection-workbench.spec.ts`: proves the real Debugging preset
 * layout (Collisions focused, the shared bottom group resized), not a real collision/spacing
 * finding — `Collisions` renders its own empty "no instrumented build" state. See that file's own
 * doc for the documented next step.
 */
test('debugger workbench layout (empty collisions state)', async ({ page }) => {
  await gotoScenario(page, { scenario: 'debugging', theme: 'light' });
  await expect(page).toHaveScreenshot('debugger-workbench.png', { fullPage: true });
});
