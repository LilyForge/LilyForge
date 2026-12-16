// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { registerCommand, unregisterCommand, getCommands, getCommand } from './index.js';

describe('command registry', () => {
  it('registerCommand makes a command discoverable by id and in the full list', () => {
    registerCommand({ id: 'test.one', label: 'Test One', run: vi.fn() });
    expect(getCommand('test.one')?.label).toBe('Test One');
    expect(getCommands().some((command) => command.id === 'test.one')).toBe(true);
    unregisterCommand('test.one');
  });

  it('registering a command with an id already in use replaces it, not duplicates it', () => {
    const first = vi.fn();
    const second = vi.fn();
    registerCommand({ id: 'test.two', label: 'First', run: first });
    registerCommand({ id: 'test.two', label: 'Second', run: second });
    expect(getCommands().filter((command) => command.id === 'test.two')).toHaveLength(1);
    expect(getCommand('test.two')?.label).toBe('Second');
    unregisterCommand('test.two');
  });

  it('unregisterCommand removes it', () => {
    registerCommand({ id: 'test.three', label: 'Gone soon', run: vi.fn() });
    unregisterCommand('test.three');
    expect(getCommand('test.three')).toBeUndefined();
  });
});
