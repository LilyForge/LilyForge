// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, expect } from '@wdio/globals';

/**
 * `commands/palette/CommandPalette.tsx`'s own `TOGGLE_BINDING = 'mod+shift+p'` maps `mod` to the
 * platform's native modifier. This suite now runs through the same embedded provider on macOS,
 * Windows and Linux, so use Command on macOS and Control elsewhere.
 */
describe('command palette', () => {
  it('opens on Ctrl+Shift+P and closes on Escape', async () => {
    await browser.keys([process.platform === 'darwin' ? 'Meta' : 'Control', 'Shift', 'p']);

    const dialog = await $('[role="dialog"]');
    await expect(dialog).toBeDisplayed();
    const input = await $('[placeholder="Type a command…"]');
    await expect(input).toBeDisplayed();

    await browser.keys('Escape');
    await expect(dialog).not.toBeDisplayed();
  });
});
