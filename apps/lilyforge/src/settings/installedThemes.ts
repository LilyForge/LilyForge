// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Installing and removing themes (`docs/THEMES.md`), shared by the Settings dialog and the command
 * palette so the two cannot come to behave differently.
 */

import i18next from '../i18n/index.js';
import type { BridgeClient } from '../bridge/client.js';
import { pickThemeFile } from '../bridge/dialog.js';
import { useLayoutStore } from '../stores/layoutStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { useThemeStore } from '../stores/themeStore.js';
import { reapplyInstalledTheme, setTheme } from './appearance.js';

function familyOf(id: string | undefined): string | undefined {
  return id?.split('/')[0];
}

function messageOf(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/**
 * Ask for a theme file, install it and put it on screen.
 *
 * Installing is asking to use it, so a new family is applied at once — the variant on the same base
 * as what is on screen when there is one, so installing a light-and-dark family from a dark
 * workbench does not flash it light. Re-installing the family already on screen (the ordinary way a
 * theme being built is updated) keeps the variant and brings its new colours.
 */
export async function installThemeFromFile(client: BridgeClient): Promise<void> {
  const source = await pickThemeFile();
  if (!source) return;
  const notifications = useNotificationsStore.getState();
  try {
    const result = await useThemeStore.getState().install(client, source);
    const layout = useLayoutStore.getState().state;
    if (familyOf(layout.installedTheme?.id) === familyOf(result.installed[0])) {
      reapplyInstalledTheme(client);
    } else {
      const variants = result.list.themes.filter((theme) => result.installed.includes(theme.id));
      const chosen = variants.find((theme) => theme.base === layout.theme) ?? variants[0];
      if (chosen) setTheme(chosen.id, client);
    }
    notifications.push({
      level: 'info',
      title: i18next.t(result.replaced ? 'themes.updated' : 'themes.installed', { name: result['family-name'] }),
    });
  } catch (error) {
    notifications.push({
      level: 'error',
      title: i18next.t('themes.installFailed'),
      message: messageOf(error),
      detail: messageOf(error),
    });
  }
}

/**
 * Remove an installed family (or a problem file, by its id). When it is the one on screen, the
 * workbench returns to its base, and the setting says so rather than naming a theme that is gone.
 */
export async function removeInstalledTheme(client: BridgeClient, id: string): Promise<void> {
  try {
    await useThemeStore.getState().uninstall(client, id);
    const layout = useLayoutStore.getState().state;
    if (familyOf(layout.installedTheme?.id) === id) {
      setTheme(layout.theme, client);
    } else {
      reapplyInstalledTheme(client);
    }
  } catch (error) {
    useNotificationsStore.getState().push({
      level: 'error',
      title: i18next.t('themes.removeFailed'),
      message: messageOf(error),
      detail: messageOf(error),
    });
  }
}
