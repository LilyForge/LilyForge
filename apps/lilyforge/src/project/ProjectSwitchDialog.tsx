// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The unsaved-changes confirmation for a project switch/close (the
 * editor's "unsaved-buffer confirmation", applied to the project-opening lifecycle).
 * Mounted once in `Shell.tsx`, alongside `SettingsDialog`/`NotificationsHost` — the same "one
 * always-mounted host reacting to a store" pattern those already use, since `projectLifecycle.ts`'s
 * `requestOpenProject`/`requestCloseProject` are called from commands and other contexts with no
 * hook context of their own to render a dialog from directly.
 */

import { useTranslation } from 'react-i18next';
import { ConfirmDialog } from '../editor/sync/ConfirmDialog.js';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { confirmPendingSwitch, useProjectSwitchStore } from './projectLifecycle.js';

export function ProjectSwitchDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const pending = useProjectSwitchStore((store) => store.pending);
  const clear = useProjectSwitchStore((store) => store.clear);

  return (
    <ConfirmDialog
      isOpen={pending !== null}
      title={t('project.switch.title')}
      message={
        pending?.kind === 'open'
          ? t('project.switch.openMessage')
          : t('project.switch.closeMessage')
      }
      confirmLabel={t('project.switch.discard')}
      cancelLabel={t('project.switch.cancel')}
      onCancel={clear}
      onConfirm={() => {
        if (bridgeClient) {
          confirmPendingSwitch(bridgeClient);
        } else {
          clear();
        }
      }}
    />
  );
}
