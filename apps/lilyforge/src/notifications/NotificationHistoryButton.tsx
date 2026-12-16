// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The notification history centre: every notification
 * this session has raised, reachable from the status bar, each error entry's full chain copyable
 * in one action.
 */

import { useTranslation } from 'react-i18next';
import { Button, Dialog } from '../design-system/primitives/index.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { NotificationActions } from './NotificationActions.js';
import './NotificationHistoryButton.css';

export function NotificationHistoryButton(): React.JSX.Element {
  const { t } = useTranslation();
  const history = useNotificationsStore((store) => store.history);
  const clearHistory = useNotificationsStore((store) => store.clearHistory);

  return (
    <Dialog
      title={t('notifications.history.title')}
      trigger={
        <Button variant="ghost" className="lf-notification-history__trigger">
          {t('notifications.history.button', { count: history.length })}
        </Button>
      }
    >
      {() => (
        <div className="lf-notification-history">
          {history.length === 0 ? (
            <p className="lf-notification-history__empty">{t('notifications.history.empty')}</p>
          ) : (
            <>
              <ul className="lf-notification-history__list">
                {history.map((item) => (
                  <li key={item.id} className={`lf-notification-history__item lf-notification-history__item--${item.level}`}>
                    <div className="lf-notification-history__item-header">
                      <span className="lf-notification-history__item-title">{item.title}</span>
                      <time className="lf-notification-history__item-time">
                        {new Date(item.createdAt).toLocaleTimeString()}
                      </time>
                    </div>
                    {item.message ? <p className="lf-notification-history__item-message">{item.message}</p> : null}
                    {/* The same actions the toast offered, still available after it is gone —
                        which is when a user actually goes looking for them. */}
                    <NotificationActions actions={item.actions} />
                    {item.detail ? (
                      <button
                        type="button"
                        className="lf-notification-history__copy"
                        onClick={() => { void navigator.clipboard.writeText(item.detail ?? ''); }}
                      >
                        {t('notifications.copyDetails')}
                      </button>
                    ) : null}
                  </li>
                ))}
              </ul>
              <Button variant="secondary" onPress={clearHistory}>
                {t('notifications.history.clear')}
              </Button>
            </>
          )}
        </div>
      )}
    </Dialog>
  );
}
