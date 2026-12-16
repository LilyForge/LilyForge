// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * ADR-0004's cross-check, over **every** command module rather than one of them.
 *
 * `registerDefaultCommands.test.ts` has checked `DEFAULT_COMMANDS` against `CLI_EQUIVALENTS` since
 * the build panels. There are now six modules (default, editor, file, project,
 * toolchain/target, navigation) and only the first was checked against anything: a command could be registered with neither a CLI
 * equivalent nor a stated reason it has none, which is exactly the drift ADR-0004's rule exists to
 * prevent. This is the one place that check covers the whole registry.
 *
 * Each command must satisfy exactly one of the two: it names a real `lilyforge` invocation, or it
 * says why no headless analogue can exist. Both, or neither, is a mistake — "both" means the
 * reason is false, and the reason is what a reviewer reads.
 */

import { describe, expect, it } from 'vitest';

import type { Command } from './registry/index.js';
import { CLI_EQUIVALENTS, DEFAULT_COMMANDS } from './registerDefaultCommands.js';
import { EDITOR_COMMANDS } from './registerEditorCommands.js';
import { FILE_COMMANDS } from './registerFileCommands.js';
import { NAVIGATION_COMMANDS } from './registerNavigationCommands.js';
import { PROJECT_COMMANDS } from './registerProjectCommands.js';
import { TRANSFORM_CLI_EQUIVALENTS, TRANSFORM_COMMANDS } from './registerTransformCommands.js';
import { PLAYBACK_CLI_EQUIVALENTS, PLAYBACK_COMMANDS } from './registerPlaybackCommands.js';
import { THEME_COMMANDS } from './registerThemeCommands.js';
import { UPDATE_COMMANDS } from './registerUpdateCommands.js';
import {
  DIAGNOSTICS_CLI_EQUIVALENTS,
  DIAGNOSTICS_COMMANDS,
} from './registerDiagnosticsCommands.js';
import {
  TOOLCHAIN_CLI_EQUIVALENTS,
  TOOLCHAIN_COMMANDS,
} from './registerToolchainCommands.js';

/** Every command this application registers, and the equivalence table that covers it (if any).
 * `registerWorkbenchCommands.ts` is deliberately absent: its commands are generated from
 * `WORKBENCH_PANELS`, each one focuses a panel, and `registerWorkbenchCommands.test.ts` already
 * asserts every one of them carries an `ideOnlyReason`. */
const MODULES: readonly { name: string; commands: readonly Command[]; equivalents: Record<string, string> }[] = [
  { name: 'default', commands: DEFAULT_COMMANDS, equivalents: CLI_EQUIVALENTS },
  { name: 'editor', commands: EDITOR_COMMANDS, equivalents: {} },
  { name: 'file', commands: FILE_COMMANDS, equivalents: {} },
  { name: 'project', commands: PROJECT_COMMANDS, equivalents: {} },
  { name: 'toolchain', commands: TOOLCHAIN_COMMANDS, equivalents: TOOLCHAIN_CLI_EQUIVALENTS },
  { name: 'navigation', commands: NAVIGATION_COMMANDS, equivalents: {} },
  { name: 'transform', commands: TRANSFORM_COMMANDS, equivalents: TRANSFORM_CLI_EQUIVALENTS },
  { name: 'playback', commands: PLAYBACK_COMMANDS, equivalents: PLAYBACK_CLI_EQUIVALENTS },
  { name: 'theme', commands: THEME_COMMANDS, equivalents: {} },
  { name: 'updates', commands: UPDATE_COMMANDS, equivalents: {} },
  { name: 'diagnostics', commands: DIAGNOSTICS_COMMANDS, equivalents: DIAGNOSTICS_CLI_EQUIVALENTS },
];

const ALL = MODULES.flatMap((module) =>
  module.commands.map((command) => ({
    module: module.name,
    command,
    equivalent: module.equivalents[command.id],
  })),
);

describe('every registered command is covered by ADR-0004', () => {
  it.each(ALL)(
    '$module/$command.id has either a CLI equivalent or a stated reason it cannot have one',
    ({ command, equivalent }) => {
      const hasEquivalent = typeof equivalent === 'string' && equivalent.length > 0;
      const hasReason = typeof command.ideOnlyReason === 'string' && command.ideOnlyReason.length > 0;
      expect(hasEquivalent || hasReason).toBe(true);
      expect(hasEquivalent && hasReason).toBe(false);
    },
  );

  it.each(ALL.filter((entry) => entry.equivalent !== undefined))(
    '$module/$command.id names a real `lilyforge` invocation',
    ({ equivalent }) => {
      expect(equivalent).toMatch(/lilyforge|Ctrl\+C/);
    },
  );

  it('every equivalence table entry names a command that exists', () => {
    const ids = new Set(ALL.map((entry) => entry.command.id));
    for (const module of MODULES) {
      for (const id of Object.keys(module.equivalents)) {
        expect(ids, `${module.name} names ${id}`).toContain(id);
      }
    }
  });

  it('no two modules register the same command id', () => {
    const ids = ALL.map((entry) => entry.command.id);
    expect(new Set(ids).size).toBe(ids.length);
  });
});
