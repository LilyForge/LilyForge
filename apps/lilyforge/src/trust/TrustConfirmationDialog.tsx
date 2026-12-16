// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Mounted once in `Shell.tsx`, alongside `SettingsDialog`/`ProjectSwitchDialog` — the same
 * "one always-mounted host reacting to a store" pattern `ProjectSwitchDialog.tsx` already
 * establishes, since `withTrustConfirmation` is called from store actions and other contexts with
 * no hook context of their own to render a dialog from directly.
 */

import { useTranslation } from 'react-i18next';
import { ConfirmDialog } from '../editor/sync/ConfirmDialog.js';
import { useTrustConfirmationStore } from './trustConfirmationStore.js';

export function TrustConfirmationDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const pending = useTrustConfirmationStore((store) => store.pending);
  const respond = useTrustConfirmationStore((store) => store.respond);

  return (
    <ConfirmDialog
      isOpen={pending !== null}
      title={t('trust.title')}
      message={t('trust.body', { reason: pending?.reason ?? '' })}
      confirmLabel={t('trust.confirm')}
      cancelLabel={t('trust.cancel')}
      onCancel={() => { respond(false); }}
      onConfirm={() => { respond(true); }}
    />
  );
}
