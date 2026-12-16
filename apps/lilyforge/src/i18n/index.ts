// SPDX-License-Identifier: GPL-3.0-or-later

import i18next from 'i18next';
import { initReactI18next } from 'react-i18next';
import en from './locales/en/translation.json';
import it from './locales/it/translation.json';

/** The `localStorage` key `LocaleSwitcher.tsx` writes to and this module reads at startup — a
 * user's language choice is a machine-local preference, not project or session state, so it
 * lives alongside the browser's own storage rather than round-tripping through the bridge the
 * way `theme` does (`stores/layoutStore.ts`'s own `LayoutState.theme`). */
export const LOCALE_STORAGE_KEY = 'lilyforge.locale';

export const SUPPORTED_LOCALES = ['en', 'it'] as const;
export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number];

function isSupportedLocale(value: string | null): value is SupportedLocale {
  return (SUPPORTED_LOCALES as readonly string[]).includes(value ?? '');
}

function initialLocale(): SupportedLocale {
  try {
    const stored = window.localStorage.getItem(LOCALE_STORAGE_KEY);
    return isSupportedLocale(stored) ? stored : 'en';
  } catch {
    // `localStorage` throws in a locked-down environment (private browsing in some browsers);
    // the default locale is the honest fallback, not a crash.
    return 'en';
  }
}

/**
 * String extraction from the first component, a real `en` locale populated
 * for real. `it` is added the same documented way — imported here, never
 * fetched, matching `docs/NON-GOALS.md` §7 (no CDN assets, no remote code). No
 * `i18next-http-backend`: every resource is bundled at build time.
 */
void i18next.use(initReactI18next).init({
  resources: {
    en: { translation: en },
    it: { translation: it },
  },
  lng: initialLocale(),
  fallbackLng: 'en',
  interpolation: {
    // React already escapes interpolated values when rendering; a second, i18next-side escape
    // would double-encode entities like `&amp;amp;`.
    escapeValue: false,
  },
  returnNull: false,
});

export default i18next;
