// SPDX-License-Identifier: MIT OR Apache-2.0

import { $, expect } from '@wdio/globals';

/**
 * `search/SearchPanel.tsx` — reachable from the default
 * layout without opening a project first (its own empty state degrades honestly rather than
 * requiring one), so this is exercisable from the same fresh-launch state every other spec in
 * this suite starts from.
 */
describe('search panel', () => {
  it('accepts a typed query and shows the query state', async () => {
    // `aria/Search` — WebdriverIO's accessible-name selector strategy, matching the dockview tab
    // by its real accessible name rather than a CSS class dockview's own internals could rename;
    // `role="tab"` is confirmed by the read_page accessibility-tree audit this suite's own specs
    // were modelled on (see `e2e/README.md`).
    const searchTab = await $('aria/Search');
    await searchTab.click();

    const input = await $('[placeholder="Search the workspace…"]');
    await input.setValue('melody');
    await expect(input).toHaveValue('melody');

    // No project is open, so the Search button stays disabled — the same honest "nothing to
    // search yet" state `search.noQuery` describes, never a request sent with nothing to search.
    const searchButton = await $('button=Search');
    await expect(searchButton).toBeDisabled();
  });
});
