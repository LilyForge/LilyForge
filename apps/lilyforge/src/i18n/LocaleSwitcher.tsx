// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one control the user has over which of the two
 * complete locales (`it`/`en`) the application speaks — `design-system/themes/ThemeSwitcher.tsx`'s
 * own pattern, applied to language instead of theme.
 *
 * The choice is a **setting** (`appearance.locale`) with an origin and a scope,
 * changeable from the Settings dialog as well, and this control is the shortcut rather than the
 * only route. `localStorage` is still written, as the cache that makes the
 * first paint correct before the bridge has answered — see `settings/appearance.ts`.
 */

import { useTranslation } from 'react-i18next';
import { Select, type SelectOption } from '../design-system/primitives/Select.js';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { setLocale } from '../settings/appearance.js';
import { SUPPORTED_LOCALES, type SupportedLocale } from './index.js';

function isSupportedLocale(value: string): value is SupportedLocale {
  return (SUPPORTED_LOCALES as readonly string[]).includes(value);
}

const LOCALE_LABELS: Record<SupportedLocale, string> = {
  en: 'English',
  it: 'Italiano',
};

export function LocaleSwitcher(): React.JSX.Element {
  const { t, i18n } = useTranslation();
  const client = useBridgeClient();
  const current = isSupportedLocale(i18n.language) ? i18n.language : 'en';

  const items: SelectOption[] = SUPPORTED_LOCALES.map((locale) => ({
    id: locale,
    label: LOCALE_LABELS[locale],
  }));

  return (
    <Select
      label={t('app.language')}
      items={items}
      value={current}
      onChange={(key) => {
        if (typeof key !== 'string' || !isSupportedLocale(key)) {
          return;
        }
        setLocale(key, client);
      }}
    />
  );
}
