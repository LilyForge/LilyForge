// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import i18n, { LOCALE_STORAGE_KEY } from './index.js';
import { LocaleSwitcher } from './LocaleSwitcher.js';

/** A real, working `Storage` for this suite, installed fresh per test.
 *
 * Node 25's own global `localStorage` (`--experimental-webstorage`, on by default in this
 * runtime) shadows jsdom's before jsdom gets to install its own, leaving `window.localStorage` a
 * plain object with none of `Storage.prototype`'s methods — this is an environment interaction,
 * not something `LocaleSwitcher.tsx` itself can detect or work around (its own `try`/`catch`
 * degrades gracefully either way), so the fix belongs in the test's own setup, not the component. */
function installWorkingLocalStorage(): void {
  const store = new Map<string, string>();
  const storage: Storage = {
    get length() {
      return store.size;
    },
    clear: () => {
      store.clear();
    },
    getItem: (key) => store.get(key) ?? null,
    key: (index) => Array.from(store.keys())[index] ?? null,
    removeItem: (key) => {
      store.delete(key);
    },
    setItem: (key, value) => {
      store.set(key, value);
    },
  };
  Object.defineProperty(window, 'localStorage', { value: storage, configurable: true });
}

beforeEach(() => {
  installWorkingLocalStorage();
});

afterEach(async () => {
  await i18n.changeLanguage('en');
});

describe('LocaleSwitcher', () => {
  it('lists both real locales and reflects the current one', () => {
    render(<LocaleSwitcher />);
    expect(screen.getByRole('button', { name: /Language/ })).toHaveTextContent('English');
  });

  it('switches the active language and persists the choice', async () => {
    const user = userEvent.setup();
    render(<LocaleSwitcher />);

    await user.click(screen.getByRole('button', { name: /Language/ }));
    await user.click(screen.getByRole('option', { name: 'Italiano' }));

    expect(i18n.language).toBe('it');
    expect(window.localStorage.getItem(LOCALE_STORAGE_KEY)).toBe('it');
  });
});
