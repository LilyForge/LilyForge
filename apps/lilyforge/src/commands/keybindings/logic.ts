// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Pure keybinding resolution and conflict detection —
 * separated from `useGlobalKeybindings.ts` and `KeybindingsSettings.tsx` so both the global
 * listener and the settings UI resolve "what is bound to what" identically, and so this, the part
 * with actual logic in it, is trivially unit-testable with no DOM.
 */

import type { Command } from '../registry/index.js';

/** `commandId`'s effective binding: its override if one was configured, else its own
 * `defaultKeybinding`. */
export function effectiveBinding(
  command: Command,
  overrides: Record<string, string>,
): string | undefined {
  return overrides[command.id] ?? command.defaultKeybinding;
}

/** The command (other than `excludingId`) currently bound to `binding`, if any — what "assigning
 * a key combination already bound to another command warns before the rebinding is confirmed"
 * checks before a rebind is applied. */
export function findConflict(
  commands: readonly Command[],
  overrides: Record<string, string>,
  binding: string,
  excludingId?: string,
): Command | undefined {
  return commands.find(
    (command) => command.id !== excludingId && effectiveBinding(command, overrides) === binding,
  );
}

/** The command currently bound to `binding`, for the global keydown listener to resolve a
 * pressed combination to an action. */
export function commandForBinding(
  commands: readonly Command[],
  overrides: Record<string, string>,
  binding: string,
): Command | undefined {
  return commands.find((command) => effectiveBinding(command, overrides) === binding);
}

/** Whether a shortcut may run while focus is inside an editable field. Modified chords are
 * intentional shortcuts, and function keys do not insert or navigate text. Every other plain key
 * remains the editor's own input. */
export function canTriggerFromEditableTarget(
  event: Pick<KeyboardEvent, 'key' | 'ctrlKey' | 'metaKey' | 'altKey'>,
): boolean {
  if (event.ctrlKey || event.metaKey || event.altKey) {
    return true;
  }
  return /^F(?:[1-9]|1[0-9]|2[0-4])$/i.test(event.key);
}
