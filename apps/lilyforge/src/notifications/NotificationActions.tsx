// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The buttons a notification's `actions` render as, shared by the toast and by notification
 * history.
 *
 * # Why one component for both
 *
 * An action has to be reachable *after* the toast is gone — a toast auto-dismisses after five
 * seconds for `info`, and the moment a user goes looking for "what was that about?" is exactly the
 * moment it is no longer on screen. Rendering the same component in both places is what makes that
 * true by construction rather than by two call sites remembering to agree.
 *
 * # A command that is not registered is not offered
 *
 * `NotificationAction.commandId` names a registered command. If nothing has registered it — a panel
 * that owns it is unmounted, a build without that feature — the button is **not rendered** rather
 * than rendered and inert. A notification never offers a button that does nothing.
 */

import { useTranslation } from 'react-i18next';
import { useCommandRegistry } from '../commands/registry/index.js';
import { Button } from '../design-system/primitives/index.js';
import type { NotificationAction } from '../stores/notificationsStore.js';
import { commandLabel } from '../commands/commandLabel.js';
import './NotificationActions.css';

export interface NotificationActionsProps {
  actions: NotificationAction[] | undefined;
  /** Called after a command runs, so a toast can dismiss itself once its action has been taken. */
  onRun?: () => void;
}

export function NotificationActions({
  actions,
  onRun,
}: NotificationActionsProps): React.JSX.Element | null {
  // Reactive, not a one-shot `getCommands()`: a notification can outlive the mount of the panel
  // that registers its command, and re-rendering when the registry changes is what lets the button
  // appear (or disappear) honestly instead of being decided once when the toast was created.
  const commands = useCommandRegistry();
  const { t } = useTranslation();
  if (!actions || actions.length === 0) {
    return null;
  }

  const resolved = actions.flatMap((action) => {
    const command = commands.find((candidate) => candidate.id === action.commandId);
    return command ? [{ action, command }] : [];
  });
  if (resolved.length === 0) {
    return null;
  }

  return (
    <div className="lf-notification-actions">
      {resolved.map(({ action, command }) => (
        <Button
          key={action.commandId}
          variant="secondary"
          size="sm"
          isDisabled={command.isEnabled ? !command.isEnabled() : false}
          onPress={() => {
            void command.run();
            onRun?.();
          }}
        >
          {action.label ?? commandLabel(t, command)}
        </Button>
      ))}
    </div>
  );
}
