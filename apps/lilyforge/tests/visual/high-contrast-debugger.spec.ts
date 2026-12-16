// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The design asks for "high-contrast theme for one dense debugger surface." This proves the
 * high-contrast theme tokens (`design-system/themes/high-contrast.css`) apply correctly across
 * the debugger workbench arrangement — the same real Debugging preset `debugger-workbench.spec.ts`
 * exercises — but is not yet "dense" in the sense of showing many real findings, for the same
 * reason documented on `inspection-workbench.spec.ts`.
 */
test('debugger workbench, high-contrast theme', async ({ page }) => {
  await gotoScenario(page, { scenario: 'debugging', theme: 'high-contrast' });
  await expect(page).toHaveScreenshot('debugger-workbench-high-contrast.png', { fullPage: true });
});
