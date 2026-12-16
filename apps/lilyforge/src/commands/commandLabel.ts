// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A command's name in the interface language. `Command.label` is the English name it was registered
 * under — what the native menu, the logs and the CLI cross-check know it by — and this is what a
 * person reads: the translation filed under the command's id, or the label itself for a command
 * that has none.
 */

import type { Command } from './registry/index.js';

type Translate = (key: string, options: { defaultValue: string }) => string;

export function commandTitleKey(id: string): string {
  // A dot would nest the key, and one command's id may be the start of another's.
  return `commandTitles.${id.replaceAll('.', '-')}`;
}

export function commandLabel(t: Translate, command: Pick<Command, 'id' | 'label'>): string {
  return t(commandTitleKey(command.id), { defaultValue: command.label });
}
