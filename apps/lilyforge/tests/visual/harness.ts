// SPDX-License-Identifier: GPL-3.0-or-later

import { expect, test, type Page } from '@playwright/test';
import type { ScenarioId } from '../../src/test/harness/scenarios.js';

const consoleFailures = new WeakMap<Page, string[]>();
test.afterEach(({ page }) => {
  expect(consoleFailures.get(page) ?? [], 'visual harness must not hide runtime or accessibility errors').toEqual([]);
});

export interface GotoScenarioOptions {
  scenario: ScenarioId;
  theme?: 'light' | 'dark' | 'high-contrast';
  locale?: 'en' | 'it';
}

/** Navigates to the visual-regression harness at a given scenario/theme/locale and waits for its
 * own `data-testid="harness-ready"` marker (`WorkbenchHarness.tsx`'s own doc) rather than a fixed
 * timeout, so a spec never screenshots a still-settling shell. */
export async function gotoScenario(page: Page, options: GotoScenarioOptions): Promise<void> {
  const failures: string[] = [];
  consoleFailures.set(page, failures);
  page.on('pageerror', (error) => failures.push(error.message));
  page.on('console', (message) => {
    if (message.type() === 'error' || message.type() === 'warning') failures.push(message.text());
  });
  const params = new URLSearchParams({ scenario: options.scenario });
  if (options.theme) {
    params.set('theme', options.theme);
  }
  if (options.locale) {
    params.set('locale', options.locale);
  }
  await page.goto(`/harness.html?${params.toString()}`);
  await page.waitForSelector('[data-testid="harness-ready"]', { state: 'attached', timeout: 15_000 });
}
