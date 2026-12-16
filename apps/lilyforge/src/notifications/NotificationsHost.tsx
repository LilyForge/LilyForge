// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The toast stack: non-invasive — `role="status"`, not
 * a modal, never blocks interaction with the rest of the shell — auto-dismissing for `info`/
 * `warning`, staying until acknowledged for `error` (a genuine failure deserves a deliberate
 * dismissal, not one the user might miss). Every toast also already lives in
 * `useNotificationsStore`'s `history` the instant it is pushed (that store's own doc) — this
 * component only ever removes an item from the *visible* stack, never from the record of it.
 */

import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useNotificationsStore, type NotificationItem } from '../stores/notificationsStore.js';
import { ICONS } from '../design-system/icons.js';
import { NotificationActions } from './NotificationActions.js';
import './NotificationsHost.css';

const CloseIcon = ICONS.close;

const AUTO_DISMISS_MS: Record<NotificationItem['level'], number | null> = {
  info: 5000,
  warning: 8000,
  error: null,
};

function Toast({ toast }: { toast: NotificationItem }): React.JSX.Element {
  const { t } = useTranslation();
  const dismissToast = useNotificationsStore((store) => store.dismissToast);

  useEffect(() => {
    const timeout = AUTO_DISMISS_MS[toast.level];
    if (timeout === null) {
      return;
    }
    const handle = setTimeout(() => { dismissToast(toast.id); }, timeout);
    return () => { clearTimeout(handle); };
  }, [toast.id, toast.level, dismissToast]);

  return (
    <div className={`lf-toast lf-toast--${toast.level}`} role="status">
      <div className="lf-toast__body">
        <span className="lf-toast__title">{toast.title}</span>
        {toast.message ? <span className="lf-toast__message">{toast.message}</span> : null}
        {/* Taking the action dismisses the toast: the user has dealt with it, and leaving it on
            screen would make an error look unresolved after they resolved it. The item stays in
            history, with the same action, either way. */}
        <NotificationActions
          actions={toast.actions}
          onRun={() => { dismissToast(toast.id); }}
        />
      </div>
      <div className="lf-toast__actions">
        {toast.detail ? (
          <button
            type="button"
            className="lf-toast__action"
            onClick={() => { void navigator.clipboard.writeText(toast.detail ?? ''); }}
          >
            {t('notifications.copyDetails')}
          </button>
        ) : null}
        <button
          type="button"
          className="lf-toast__dismiss"
          onClick={() => { dismissToast(toast.id); }}
          aria-label={t('common.close', 'Close')}
        >
          <CloseIcon aria-hidden="true" className="lf-toast__dismiss-icon" />
        </button>
      </div>
    </div>
  );
}

export function NotificationsHost(): React.JSX.Element {
  const toasts = useNotificationsStore((store) => store.toasts);
  return (
    <div className="lf-toast-stack" aria-live="polite">
      {toasts.map((toast) => (
        <Toast key={toast.id} toast={toast} />
      ))}
    </div>
  );
}
