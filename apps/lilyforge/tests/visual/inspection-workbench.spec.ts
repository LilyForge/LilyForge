// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The design system asks for "a selected grob and
 * provenance state." This spec proves the real thing the Inspection preset controls — panel
 * arrangement and focus — but does not yet seed an actual grob selection or provenance chain
 * fixture, so it screenshots Grob Inspector's own honest empty state rather than populated
 * evidence. Extending `test/harness/scenarios.ts`'s `inspection` entry with real
 * `grob/hit-test`/`trace/provenance` fixture responses, and a selection made through the same
 * `useGrobInspectorStore` action a real click drives, is the documented next step,
 * not done here.
 */
test('inspection workbench layout (empty grob-selection state)', async ({ page }) => {
  await gotoScenario(page, { scenario: 'inspection', theme: 'light' });
  await expect(page).toHaveScreenshot('inspection-workbench.png', { fullPage: true });
});
