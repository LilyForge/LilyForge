// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The central command registry: every user-invokable
 * action, registered once with a stable id, a label and a handler. The Command Palette
 * (`commands/palette`) and keybinding configuration (`commands/keybindings`) both read this same
 * registry — neither wires a keyboard shortcut on its own, which is the whole point of having one
 * registry instead of each feature owning its own.
 *
 * Backed by a `zustand` store internally, for the same reason every other piece of reactive state
 * in this app is: a component (the palette, a settings list) needs to re-render when a panel
 * registers or unregisters its own commands on mount/unmount. The exported surface stays the plain
 * function API the build panels' own API sketch specifies (`registerCommand`/`getCommands`) — `
 * useCommandRegistry` is the additional, additive hook a reactive consumer needs.
 */

import { create } from 'zustand';
import { useShallow } from 'zustand/react/shallow';

export interface Command {
  id: string;
  label: string;
  /** A human-readable grouping, e.g. `"Build"`, `"Settings"` — how the palette and the keybinding
   * list both organise a growing command set. */
  category?: string;
  defaultKeybinding?: string;
  /** Evaluated fresh every time the palette renders; a command with no `isEnabled` is always
   * enabled. Never hides a command from the palette — a disabled command stays visible and
   * explains why it cannot run right now, per the "showing the current keybinding for each
   * command" implying every registered command is always discoverable. */
  isEnabled?: () => boolean;
  run: () => void | Promise<void>;
  /**
   * Set only for a command that has no headless `lilyforge` CLI equivalent by nature — a native
   * OS file/folder dialog, for instance, has no meaningful stdin/stdout analogue at all
   * (the CLI already takes a path
   * as a plain argument; it does not "open a dialog"). `registerDefaultCommands.ts`'s
   * `CLI_EQUIVALENTS` cross-check exists to stop the palette from silently growing action surface
   * no headless equivalent covers — an `ideOnlyReason` is the documented, explicit escape from
   * that check for a command where the check's own premise (a CLI analogue could exist) does not
   * hold, rather than a fake mapping or an omitted command. State *why* concisely; the reviewing
   * test (`registerDefaultCommands.test.ts`) only checks that this is non-empty, not its wording. */
  ideOnlyReason?: string;
}

interface RegistryStore {
  commands: Record<string, Command>;
}

const useRegistryStore = create<RegistryStore>(() => ({ commands: {} }));

export function registerCommand(command: Command): void {
  useRegistryStore.setState((state) => ({
    commands: { ...state.commands, [command.id]: command },
  }));
}

export function unregisterCommand(id: string): void {
  useRegistryStore.setState((state) => {
    const { [id]: _removed, ...rest } = state.commands;
    return { commands: rest };
  });
}

export function getCommands(): Command[] {
  return Object.values(useRegistryStore.getState().commands);
}

export function getCommand(id: string): Command | undefined {
  return useRegistryStore.getState().commands[id];
}

/** Reactive form of {@link getCommands}, for the palette and the keybinding list. `useShallow`
 * compares the derived array element-by-element rather than by reference — without it, deriving a
 * fresh array from `state.commands` inside the selector on every call gives `useSyncExternalStore`
 * a new snapshot every render even when nothing changed, which is an infinite render loop, not
 * only a wasted one. */
export function useCommandRegistry(): Command[] {
  return useRegistryStore(useShallow((state) => Object.values(state.commands)));
}
