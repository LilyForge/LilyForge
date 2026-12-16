// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one global `keydown` listener every registered command's keybinding is matched against
 * — mounted once, in `Shell.tsx`, not per panel; a
 * panel only ever registers into `commands/registry`, never adds its own listener.
 */

import { useEffect } from 'react';
import { useCommandRegistry } from '../registry/index.js';
import { useLayoutStore } from '../../stores/layoutStore.js';
import { getCurrentBridgeClient } from '../../bridge/currentClient.js';
import { normalizeKeyEvent } from './format.js';
import { canTriggerFromEditableTarget, commandForBinding } from './logic.js';

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  return target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable;
}

export function useGlobalKeybindings(): void {
  const commands = useCommandRegistry();
  const overrides = useLayoutStore((store) => store.state.keybindings);
  const recordRecentCommand = useLayoutStore((store) => store.recordRecentCommand);

  useEffect(() => {
    function onKeyDown(event: KeyboardEvent): void {
      const binding = normalizeKeyEvent(event);
      if (!binding) {
        return;
      }
      // Plain keys that edit or navigate text remain the field's own input. Function keys are
      // shortcuts rather than text input, so F1 must still reach contextual help inside Monaco.
      if (isEditableTarget(event.target) && !canTriggerFromEditableTarget(event)) {
        return;
      }
      const command = commandForBinding(commands, overrides, binding);
      if (!command || (command.isEnabled && !command.isEnabled())) {
        return;
      }
      event.preventDefault();
      recordRecentCommand(command.id, getCurrentBridgeClient());
      void command.run();
    }

    window.addEventListener('keydown', onKeyDown);
    return () => { window.removeEventListener('keydown', onKeyDown); };
  }, [commands, overrides, recordRecentCommand]);
}
