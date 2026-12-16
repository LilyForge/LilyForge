// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The "representative dialog, empty, loading and error states," covered by one scenario
 * (`test/harness/scenarios.ts`'s `dialogs`): the Settings dialog opened with `settings/get`
 * deliberately left unmocked (its real, permanent "Loading settings…" loading state) over the
 * Explorer's own real "No project open" empty state, plus a real error toast pushed through
 * `useNotificationsStore` the same way a failed build's own error path does.
 */
test('dialog + empty + loading + error states', async ({ page }) => {
  await gotoScenario(page, { scenario: 'dialogs', theme: 'light' });
  await expect(page).toHaveScreenshot('dialog-states.png', { fullPage: true });
});
