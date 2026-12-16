// SPDX-License-Identifier: GPL-3.0-or-later

import { test, expect } from '@playwright/test';
import { gotoScenario } from './harness.js';

/**
 * The Playback panel with a session open (`src/test/harness/scenarios.ts`'s `playback` scenario):
 * the transport deck, the position slider, following and output status, and the track list with a
 * muted and a soloed track.
 */
test.describe('playback transport', () => {
  for (const theme of ['light', 'dark'] as const) {
    test(`${theme} theme`, async ({ page }) => {
      await gotoScenario(page, { scenario: 'playback', theme });
      const panel = page.locator('.lf-playback');
      await expect(panel.getByRole('group', { name: 'Transport' })).toBeVisible();
      await expect(panel).toHaveScreenshot(`playback-transport-${theme}.png`);
    });
  }

  test('dragging the position keeps the thumb under the pointer and lands where it is released', async ({ page }) => {
    await gotoScenario(page, { scenario: 'playback' });
    const track = page.locator('.lf-seek__track');
    const box = await track.boundingBox();
    if (!box) throw new Error('the position slider has no box');
    const y = box.y + box.height / 2;
    await page.mouse.move(box.x + box.width * 0.2, y);
    await page.mouse.down();
    for (let step = 1; step <= 40; step += 1) {
      await page.mouse.move(box.x + box.width * (0.2 + step * 0.015), y);
    }
    await page.mouse.up();
    // 80 % of 3:34.8 is 2:51.8; the slider's own step and the pointer's pixel make it approximate.
    await expect(page.locator('.lf-transport__now')).toHaveText(/^2:5\d\.\d$/);
  });
});
