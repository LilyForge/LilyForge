// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { PROJECT_COMMANDS } from './registerProjectCommands.js';

describe('every project-lifecycle command states why it has no CLI equivalent', () => {
  it.each(PROJECT_COMMANDS)('$id sets a non-empty ideOnlyReason', (command) => {
    expect(command.ideOnlyReason).toBeTruthy();
  });
});

// The native File menu's accelerators do not fire on Windows while the webview has focus.
describe('File menu shortcuts are also bound in the webview', () => {
  it.each([
    ['project.openFolder', 'mod+o'],
    ['project.openFile', 'mod+shift+o'],
    ['project.newFromTemplate', 'mod+shift+n'],
  ])('%s is bound to %s', (id, binding) => {
    expect(PROJECT_COMMANDS.find((command) => command.id === id)?.defaultKeybinding).toBe(binding);
  });
});
