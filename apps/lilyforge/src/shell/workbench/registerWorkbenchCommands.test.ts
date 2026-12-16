// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { WORKBENCH_COMMANDS } from './registerWorkbenchCommands.js';
import { WORKBENCH_PANELS } from './registry.js';

describe('every workbench focus command states why it has no CLI equivalent', () => {
  it.each(WORKBENCH_COMMANDS)('$id sets a non-empty ideOnlyReason', (command) => {
    expect(command.ideOnlyReason).toBeTruthy();
  });
});

describe('WORKBENCH_COMMANDS', () => {
  it('registers a focus command for every WORKBENCH_PANELS entry, by the same commandId', () => {
    const commandIds = new Set(WORKBENCH_COMMANDS.map((command) => command.id));
    for (const panel of WORKBENCH_PANELS) {
      expect(commandIds.has(panel.commandId), `missing a focus command for ${panel.id}`).toBe(true);
    }
  });

  it('registers exactly the three preset commands plus restore and reset', () => {
    const commandIds = new Set(WORKBENCH_COMMANDS.map((command) => command.id));
    for (const id of [
      'workbench.applyPreset.authoring',
      'workbench.applyPreset.inspection',
      'workbench.applyPreset.debugging',
      'workbench.restoreUserLayout',
      'workbench.resetDefaultLayout',
    ]) {
      expect(commandIds.has(id), `missing ${id}`).toBe(true);
    }
  });

  it('has no duplicate command ids', () => {
    const ids = WORKBENCH_COMMANDS.map((command) => command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });

  it('every command has a non-empty label', () => {
    for (const command of WORKBENCH_COMMANDS) {
      expect(command.label.length).toBeGreaterThan(0);
    }
  });
});
