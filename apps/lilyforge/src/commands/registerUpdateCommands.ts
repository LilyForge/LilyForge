// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Check for Updates, and the optional check at start-up.
 *
 * The start-up check runs only when `updates.check-on-startup` is on, which it is not by default,
 * and only once per launch. It never downloads anything: when a newer version exists it raises a
 * notification whose action opens the same dialog the command does.
 */

import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';

import { useNotificationsStore } from '../stores/notificationsStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useUpdateStore } from '../updates/updateStore.js';
import { registerCommand, unregisterCommand, type Command } from './registry/index.js';

function currentChannel(): 'stable' | 'beta' {
  return useSettingsStore.getState().settings?.value.updates?.channel ?? 'stable';
}

export const UPDATE_COMMANDS: Command[] = [
  {
    id: 'updates.check',
    label: 'Help: Check for Updates…',
    category: 'Help',
    ideOnlyReason:
      'Updates replace the installed desktop application; the CLI is updated by installing a new package.',
    run: async () => {
      await useUpdateStore.getState().showAndCheck(currentChannel());
    },
  },
];

export function useRegisterUpdateCommands(): void {
  const { t } = useTranslation();
  const checked = useRef(false);
  const settings = useSettingsStore((store) => store.settings);

  useEffect(() => {
    for (const command of UPDATE_COMMANDS) {
      registerCommand(command);
    }
    return () => {
      for (const command of UPDATE_COMMANDS) {
        unregisterCommand(command.id);
      }
    };
  }, []);

  useEffect(() => {
    if (checked.current || !settings?.value.updates?.['check-on-startup']) {
      return;
    }
    checked.current = true;
    void useUpdateStore
      .getState()
      .check(currentChannel())
      .then((offer) => {
        if (offer) {
          useNotificationsStore.getState().push({
            level: 'info',
            title: t('updates.available', { version: offer.version }),
            actions: [{ commandId: 'updates.check', label: t('updates.show') }],
          });
        }
      });
  }, [settings, t]);
}
