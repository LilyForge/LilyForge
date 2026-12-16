// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * All six diagnostic panels, with an instrumented build behind them
 * (`src/test/harness/debuggerFixture.ts`).
 *
 * Until this spec existed none of their interiors was in visual regression, and not by oversight:
 * each refuses to render anything but an empty state until it finds a build carrying a `manifest`
 * artifact, so an empty harness could only ever screenshot the same "no instrumented build yet"
 * message six times over. Their contents were consequently the least-reviewed surfaces left in the
 * application.
 */
const PANELS = [
  'Grob Inspector',
  'Collisions',
  'Spacing',
  'Scheme Console',
  'Explanation',
  'Metadata',
] as const;

test.describe('diagnostic panels', () => {
  for (const panel of PANELS) {
    test(panel, async ({ page }) => {
      await gotoScenario(page, { scenario: 'instrumented', theme: 'dark' });
      // Opened through the rail, the way a user reaches a panel that a fresh session does not
      // open (`shell/workbench/layout.ts`'s deferred placements) — not by driving dockview
      // directly, so the spec exercises the real path.
      await page.getByRole('button', { name: panel, exact: true }).click();
      await expect(page).toHaveScreenshot(`debugger-${panel.toLowerCase().replace(/ /g, '-')}-dark.png`);
    });
  }
});
