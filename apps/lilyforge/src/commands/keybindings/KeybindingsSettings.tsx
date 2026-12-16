// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Configurable keybindings: every registered command,
 * its current effective binding, and a capture-the-next-keystroke rebind flow. Assigning a
 * combination already in use by another command shows a conflict warning and waits for an
 * explicit "overwrite" confirmation — it never silently reassigns.
 */

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Button } from '../../design-system/primitives/index.js';
import { useCommandRegistry, type Command } from '../registry/index.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { getCurrentBridgeClient } from '../../bridge/currentClient.js';
import { normalizeKeyEvent, displayKeybinding } from './format.js';
import { effectiveBinding, findConflict } from './logic.js';
import { commandLabel } from '../commandLabel.js';
import './KeybindingsSettings.css';

interface PendingConflict {
  commandId: string;
  binding: string;
  other: Command;
}

export function KeybindingsSettings(): React.JSX.Element {
  const { t } = useTranslation();
  const commands = useCommandRegistry();
  const overrides = useLayoutStore((store) => store.state.keybindings);
  const setKeybinding = useLayoutStore((store) => store.setKeybinding);
  const [capturingId, setCapturingId] = useState<string | null>(null);
  const [conflict, setConflict] = useState<PendingConflict | null>(null);

  useEffect(() => {
    if (!capturingId) {
      return;
    }
    function onKeyDown(event: KeyboardEvent): void {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === 'Escape') {
        setCapturingId(null);
        return;
      }
      const binding = normalizeKeyEvent(event);
      if (!binding || !capturingId) {
        return;
      }
      const other = findConflict(commands, overrides, binding, capturingId);
      setCapturingId(null);
      if (other) {
        setConflict({ commandId: capturingId, binding, other });
      } else {
        setKeybinding(capturingId, binding, getCurrentBridgeClient());
      }
    }
    // Captured on the window in the capture phase, ahead of every other keydown listener
    // (`useGlobalKeybindings`, Monaco's own `addCommand`s) — while rebinding, the pressed key must
    // never also trigger whatever it is currently bound to.
    window.addEventListener('keydown', onKeyDown, true);
    return () => { window.removeEventListener('keydown', onKeyDown, true); };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- `capturingId` guards re-registration on every keystroke already
  }, [capturingId]);

  return (
    <div className="lf-keybindings">
      <ul className="lf-keybindings__list">
        {commands.map((command) => {
          const binding = effectiveBinding(command, overrides);
          return (
            <li key={command.id} className="lf-keybindings__row">
              <span className="lf-keybindings__label">{commandLabel(t, command)}</span>
              <button
                type="button"
                className="lf-keybindings__binding"
                onClick={() => { setCapturingId(command.id); }}
              >
                {capturingId === command.id
                  ? t('commands.keybindings.pressKey')
                  : binding
                    ? displayKeybinding(binding)
                    : t('commands.keybindings.unbound')}
              </button>
              {command.id in overrides ? (
                <Button
                  variant="ghost"
                  onPress={() => { setKeybinding(command.id, undefined, getCurrentBridgeClient()); }}
                >
                  {t('commands.keybindings.reset')}
                </Button>
              ) : null}
            </li>
          );
        })}
      </ul>
      {conflict ? (
        <div className="lf-keybindings__conflict" role="alertdialog" aria-label={t('commands.keybindings.conflictTitle')}>
          <p>
            {t('commands.keybindings.conflict', {
              key: displayKeybinding(conflict.binding),
              other: commandLabel(t, conflict.other),
            })}
          </p>
          <div className="lf-keybindings__conflict-actions">
            <Button variant="secondary" onPress={() => { setConflict(null); }}>
              {t('commands.keybindings.cancel')}
            </Button>
            <Button
              variant="primary"
              onPress={() => {
                const client = getCurrentBridgeClient();
                setKeybinding(conflict.other.id, undefined, client);
                setKeybinding(conflict.commandId, conflict.binding, client);
                setConflict(null);
              }}
            >
              {t('commands.keybindings.overwrite')}
            </Button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
