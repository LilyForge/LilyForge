// SPDX-License-Identifier: MIT OR Apache-2.0

import { browser, $, expect } from '@wdio/globals';

/**
 * `design-system/themes/ThemeSwitcher.tsx` and `i18n/LocaleSwitcher.tsx` — the two status-bar controls a user has over the running app's own
 * presentation. Both are checked here against the real, running window rather than jsdom, because
 * both ultimately depend on `document.documentElement`/`i18next`'s live instance in a way a
 * component test can only simulate.
 */
describe('theme switcher', () => {
  it("changes the document root's data-theme attribute", async () => {
    const before = await browser.execute(() => document.documentElement.getAttribute('data-theme'));

    const trigger = await $('.lf-status-bar__theme-switcher .lf-select__trigger');
    await trigger.click();
    const darkOption = await $("//*[@role='option' and normalize-space(.)='Dark']");
    await darkOption.click();

    await browser.waitUntil(
      async () => (await browser.execute(() => document.documentElement.getAttribute('data-theme'))) === 'dark',
      { timeoutMsg: 'data-theme never changed to dark' },
    );
    const after = await browser.execute(() => document.documentElement.getAttribute('data-theme'));
    expect(after).toBe('dark');
    expect(after).not.toBe(before);
  });
});

describe('locale switcher', () => {
  // Spec files run in alphabetical order by default (`app-launch`, `command-palette`,
  // `search-panel`, `theme-and-locale`), which already puts this after every other English-text
  // assertion in the suite — but restoring English here regardless means this file stays correct
  // on its own if it is ever run in isolation, or the run order changes.
  after(async () => {
    const trigger = await $('.lf-status-bar__locale-switcher .lf-select__trigger');
    await trigger.click();
    const englishOption = await $("//*[@role='option' and normalize-space(.)='English']");
    await englishOption.click();
  });

  it('switches the visible UI language to Italian', async () => {
    const trigger = await $('.lf-status-bar__locale-switcher .lf-select__trigger');
    await trigger.click();
    const italianOption = await $("//*[@role='option' and normalize-space(.)='Italiano']");
    await italianOption.click();

    // `shell.sidebar.placeholder` — "Nessun progetto aperto — niente da esplorare ancora" in
    // `src/i18n/locales/it/translation.json`, the same key `app-launch.spec.ts` reads in English.
    const placeholder = await $('.lf-empty-state__message');
    await expect(placeholder).toBeDisplayed();
    await expect(placeholder).toHaveText(expect.stringContaining('Nessun progetto aperto'));
  });
});
