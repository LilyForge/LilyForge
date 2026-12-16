// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Theme and locale as **settings**.
 *
 * # The problem this fixes
 *
 * Theme and locale were not settings at all. Theme lived in the session layout, locale in
 * `localStorage`, and each had exactly one control — a status-bar switcher — with no origin, no
 * scope, and no presence in the Settings dialog a user would open to look for them. The audit's
 * acceptance is explicit: they are settings *and* "any shortcut control that remains" writes
 * through the same model.
 *
 * # Why the old storage stays anyway
 *
 * Both are needed **before** the bridge answers. The theme is applied by `ThemeProvider` on the
 * first paint and the locale by `i18n/index.ts` before React renders at all; waiting for
 * `settings/get` would mean a flash of the wrong theme and a frame of the wrong language on every
 * start. So each write goes to both places: the setting is the record of intent, with an origin
 * and a scope, and the local copy is the cache that makes start-up correct. They cannot disagree,
 * because this module is the only thing that writes either.
 */

import i18next from 'i18next';

import type { BridgeClient } from '../bridge/client.js';
import { LOCALE_STORAGE_KEY, SUPPORTED_LOCALES, type SupportedLocale } from '../i18n/index.js';
import { log } from '../log.js';
import { useLayoutStore, type Theme } from '../stores/layoutStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { findInstalledTheme, useThemeStore } from '../stores/themeStore.js';

/** The settings key each control writes. */
export const THEME_KEY = 'appearance.theme';
export const LOCALE_KEY = 'appearance.locale';

/** The theme setting's own vocabulary, which differs from the layout store's by one name: the
 * setting has a `system` option ("follow the operating system") that the session layout never
 * modelled. `system` maps to `light` for the immediate application, which is what the layout store
 * already defaults to. */
function themeForLayout(theme: string): Theme {
  switch (theme) {
    case 'dark':
      return 'dark';
    case 'high-contrast':
      return 'high-contrast';
    default:
      return 'light';
  }
}

/** Whether a theme setting's value names an installed theme (`family/variant`) rather than a
 * built-in one. The bridge has already refused anything that is neither. */
export function isInstalledThemeId(theme: string): boolean {
  return theme.includes('/');
}

/**
 * Put the theme a setting value names on screen.
 *
 * An installed theme that is not in the loaded list is one of two things. Before `themes/list` has
 * answered, it is simply not known yet: whatever the session layout restored stays on screen, which
 * is the same theme's cached colours. After, it has been removed: its colours go and its base — the
 * built-in theme already on screen beneath them — stays, rather than jumping to a default nobody
 * chose.
 */
function applyThemeValue(theme: string, client: BridgeClient | undefined): void {
  const layout = useLayoutStore.getState();
  if (!isInstalledThemeId(theme)) {
    layout.setTheme(themeForLayout(theme), client);
    return;
  }
  const installed = findInstalledTheme(theme);
  if (installed) {
    layout.setTheme(installed.base, client, { id: installed.id, properties: installed.properties });
  } else if (useThemeStore.getState().status === 'ready' && layout.state.installedTheme) {
    layout.setTheme(layout.state.theme, client);
  }
}

/**
 * Re-apply the installed theme on screen after the installed themes changed: a re-installed family
 * brings its new colours, a removed one falls back to its base.
 */
export function reapplyInstalledTheme(client: BridgeClient | undefined): void {
  const current = useLayoutStore.getState().state.installedTheme;
  if (current) applyThemeValue(current.id, client);
}

/**
 * Change the theme: applied immediately, and recorded as a setting.
 *
 * The immediate application is not a duplicate of the setting — it *is* what `applies: immediate`
 * means for this key, and doing it here rather than waiting for `settings/get` to come back is why
 * the control feels like a switch instead of a request.
 */
export function setTheme(theme: string, client: BridgeClient | undefined): void {
  applyThemeValue(theme, client);
  if (!client) {
    return;
  }
  void useSettingsStore
    .getState()
    .set(client, THEME_KEY, theme)
    .catch((error: unknown) => {
      // The theme is already applied and already in the session layout; failing to record it as a
      // setting costs its origin and its scope, not the change itself.
      log.warn('appearance', 'could not record the theme as a setting', error);
    });
}

/** Change the interface language: applied immediately, cached for the next start, recorded as a
 * setting. */
export function setLocale(locale: SupportedLocale, client: BridgeClient | undefined): void {
  void i18next.changeLanguage(locale);
  try {
    window.localStorage.setItem(LOCALE_STORAGE_KEY, locale);
  } catch {
    // A locked-down `localStorage` means the choice does not survive a reload through the cache —
    // the setting below still records it, and the in-session change above still applies.
  }
  if (!client) {
    return;
  }
  void useSettingsStore
    .getState()
    .set(client, LOCALE_KEY, locale)
    .catch((error: unknown) => {
      log.warn('appearance', 'could not record the locale as a setting', error);
    });
}

/**
 * Apply whatever the resolved settings say, once they arrive at start-up.
 *
 * The settings are authoritative and the local copies are the cache, so this is what makes a theme
 * set on another machine (through a workspace configuration file checked into the project) take
 * effect here. A setting nobody has set leaves the local value alone rather than resetting it: the
 * default is "whatever you had", not "light".
 */
export function applyAppearanceSettings(client: BridgeClient | undefined): void {
  const settings = useSettingsStore.getState().settings;
  if (!settings) {
    return;
  }
  const appearance = (settings.value as { appearance?: { theme?: string; locale?: string } })
    .appearance;
  if (!appearance) {
    return;
  }
  const origins = new Set(settings.origins.map((origin) => origin.key));
  const theme = appearance.theme;
  if (theme && origins.has(THEME_KEY)) {
    if (isInstalledThemeId(theme) && client && useThemeStore.getState().status !== 'ready') {
      // The installed themes may not have been listed yet; until they are, the session layout's
      // cached copy of this same theme is what is on screen.
      void useThemeStore
        .getState()
        .load(client)
        .then(
          () => { applyThemeValue(theme, client); },
          (error: unknown) => { log.warn('appearance', 'could not list the installed themes', error); },
        );
    } else {
      applyThemeValue(theme, client);
    }
  }
  if (
    appearance.locale
    && origins.has(LOCALE_KEY)
    && (SUPPORTED_LOCALES as readonly string[]).includes(appearance.locale)
    && i18next.language !== appearance.locale
  ) {
    void i18next.changeLanguage(appearance.locale);
  }
}
