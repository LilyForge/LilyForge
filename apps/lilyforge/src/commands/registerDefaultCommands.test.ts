// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_COMMANDS, CLI_EQUIVALENTS } from './registerDefaultCommands.js';
import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import type { BridgeClient } from '../bridge/client.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useTargetStore } from '../stores/targetStore.js';

vi.mock('../bridge/currentClient.js', () => ({ getCurrentBridgeClient: vi.fn() }));
// The trust dialog is not under test: run the request as an already-trusted-or-not-needed build.
vi.mock('../trust/withTrustConfirmation.js', () => ({
  withTrustConfirmation: (_title: string, request: (trust: boolean) => Promise<unknown>) =>
    request(false),
}));

describe('every default command has a documented CLI equivalent', () => {
  it('CLI_EQUIVALENTS covers every registered default command, with no orphaned entries either way', () => {
    const commandIds = DEFAULT_COMMANDS.map((command) => command.id).sort();
    const equivalentIds = Object.keys(CLI_EQUIVALENTS).sort();
    expect(equivalentIds).toEqual(commandIds);
  });

  it.each(DEFAULT_COMMANDS)('$id names a real `lilyforge` invocation', (command) => {
    expect(CLI_EQUIVALENTS[command.id]).toMatch(/lilyforge|Ctrl\+C/);
  });
});

describe('Build commands follow the active target', () => {
  const run = vi.fn(() => Promise.resolve('build-1'));

  beforeEach(() => {
    run.mockClear();
    vi.mocked(getCurrentBridgeClient).mockReturnValue({} as BridgeClient);
    useBuildStore.setState({ run });
  });

  const command = (id: string) => {
    const found = DEFAULT_COMMANDS.find((candidate) => candidate.id === id);
    if (!found) {
      throw new Error(`no command ${id}`);
    }
    return found;
  };

  it('build.start builds the entry and profile the status bar names', async () => {
    useTargetStore.setState({ activeTargetId: 'parts/violin.ly::default' });

    await command('build.start').run();

    expect(run).toHaveBeenCalledWith(expect.anything(), {
      entry: 'parts/violin.ly',
      profile: 'default',
      target: 'parts/violin.ly::default',
      trust: false,
    });
  });

  it('build.check checks that entry under the check profile', async () => {
    useTargetStore.setState({ activeTargetId: 'parts/violin.ly::default' });

    await command('build.check').run();

    expect(run).toHaveBeenCalledWith(expect.anything(), {
      entry: 'parts/violin.ly',
      profile: 'check',
      target: 'parts/violin.ly::default',
      trust: false,
    });
  });

  it('build.start leaves the choice to the project when no target is active', async () => {
    useTargetStore.setState({ activeTargetId: null });

    await command('build.start').run();

    expect(run).toHaveBeenCalledWith(expect.anything(), { trust: false });
  });
});
