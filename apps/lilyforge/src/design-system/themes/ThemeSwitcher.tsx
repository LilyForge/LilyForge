// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { Select, type SelectOption } from '../primitives/Select.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { isInstalledThemeId, setTheme, THEME_KEY } from '../../settings/appearance.js';
import { useSettingsStore } from '../../stores/settingsStore.js';
import { useThemeStore } from '../../stores/themeStore.js';
import type { BridgeClient } from '../../bridge/client.js';

export interface ThemeSwitcherProps {
  bridgeClient: BridgeClient | undefined;
}

/** The four built-in values the `appearance.theme` setting takes, before any installed theme.
 * `system` is the setting's own addition — the session layout never modelled "follow the operating
 * system" — and is offered here so the switcher and the Settings dialog present the same choices. */
const THEME_IDS = ['system', 'light', 'dark', 'high-contrast'] as const;

/** "switchable at runtime, persisted per the session state."
 *
 * This writes **through the settings model**: the theme is
 * a setting with an origin and a scope, changeable from the Settings dialog too, and this control
 * is the shortcut rather than the only route. See `settings/appearance.ts` for why the session
 * layout is still written as well. */
export function ThemeSwitcher({ bridgeClient }: ThemeSwitcherProps): React.JSX.Element {
  const { t } = useTranslation();
  const layoutTheme = useLayoutStore((store) => store.state.theme);
  const layoutInstalled = useLayoutStore((store) => store.state.installedTheme);
  const settingsValue = useSettingsStore((store) => store.settings);
  const installed = useThemeStore((store) => store.list.themes);
  const status = useThemeStore((store) => store.status);

  useEffect(() => {
    if (bridgeClient && status === 'idle') {
      useThemeStore.getState().load(bridgeClient).catch(() => {
        // Only the built-in themes are offered; the Settings dialog says why the rest are not.
      });
    }
  }, [bridgeClient, status]);

  // The setting when somebody has set it, else whatever the session layout is applying — so the
  // control shows what is actually on screen rather than a default nobody chose.
  const configured = settingsValue?.value.appearance?.theme;
  const isSet = settingsValue?.origins.some((origin) => origin.key === THEME_KEY) ?? false;
  const current = isSet && configured ? configured : (layoutInstalled?.id ?? layoutTheme);

  const items: SelectOption[] = [
    { id: 'system', label: t('theme.system') },
    { id: 'light', label: t('theme.light') },
    { id: 'dark', label: t('theme.dark') },
    { id: 'high-contrast', label: t('theme.highContrast') },
    ...installed.map((theme) => ({ id: theme.id, label: theme.name })),
  ];
  // An installed theme on screen before the list arrives (or when it cannot be read) is still named,
  // by its id, rather than leaving the control blank.
  if (isInstalledThemeId(current) && !items.some((item) => item.id === current)) {
    items.push({ id: current, label: current });
  }

  return (
    <Select
      label={t('theme.label')}
      items={items}
      value={current}
      onChange={(key) => {
        if (
          typeof key === 'string'
          && ((THEME_IDS as readonly string[]).includes(key) || (isInstalledThemeId(key) && installed.some((theme) => theme.id === key)))
        ) {
          setTheme(key, bridgeClient);
        }
      }}
    />
  );
}
