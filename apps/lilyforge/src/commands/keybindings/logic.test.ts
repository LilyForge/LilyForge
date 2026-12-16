// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import {
  canTriggerFromEditableTarget,
  effectiveBinding,
  findConflict,
  commandForBinding,
} from './logic.js';
import type { Command } from '../registry/index.js';

function command(id: string, defaultKeybinding?: string): Command {
  return { id, label: id, defaultKeybinding, run: vi.fn() };
}

describe('effectiveBinding', () => {
  it('an override wins over the default', () => {
    const cmd = command('build.start', 'mod+b');
    expect(effectiveBinding(cmd, { 'build.start': 'mod+shift+b' })).toBe('mod+shift+b');
  });

  it('falls back to the command default with no override', () => {
    const cmd = command('build.start', 'mod+b');
    expect(effectiveBinding(cmd, {})).toBe('mod+b');
  });

  it('a command with no default and no override is unbound', () => {
    expect(effectiveBinding(command('no.default'), {})).toBeUndefined();
  });
});

describe('findConflict', () => {
  it('finds another command already bound to the same combination', () => {
    const commands = [command('a', 'mod+p'), command('b', 'mod+shift+p')];
    const conflict = findConflict(commands, {}, 'mod+p');
    expect(conflict?.id).toBe('a');
  });

  it('excludes the command being rebound from its own conflict check', () => {
    const commands = [command('a', 'mod+p')];
    expect(findConflict(commands, {}, 'mod+p', 'a')).toBeUndefined();
  });

  it('no conflict when nothing else uses that combination', () => {
    const commands = [command('a', 'mod+p')];
    expect(findConflict(commands, {}, 'mod+k')).toBeUndefined();
  });

  it('respects overrides, not only defaults', () => {
    const commands = [command('a', 'mod+p'), command('b', 'mod+k')];
    // `b` was rebound onto what `a` uses by default — a real conflict now.
    const conflict = findConflict(commands, { b: 'mod+p' }, 'mod+p', 'c');
    expect(conflict?.id).toBe('a');
  });
});

describe('commandForBinding', () => {
  it('resolves a pressed combination to the command bound to it', () => {
    const commands = [command('a', 'mod+p')];
    expect(commandForBinding(commands, {}, 'mod+p')?.id).toBe('a');
  });

  it('an override shadows the default it replaced (the old default no longer resolves)', () => {
    const commands = [command('a', 'mod+p')];
    expect(commandForBinding(commands, { a: 'mod+shift+p' }, 'mod+p')).toBeUndefined();
    expect(commandForBinding(commands, { a: 'mod+shift+p' }, 'mod+shift+p')?.id).toBe('a');
  });
});

describe('canTriggerFromEditableTarget', () => {
  const key = (value: string, modifiers = {}) => ({
    key: value,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    ...modifiers,
  });

  it('allows F1 contextual help while the cursor is inside the editor', () => {
    expect(canTriggerFromEditableTarget(key('F1'))).toBe(true);
  });

  it('keeps plain editing and navigation keys inside the editor', () => {
    expect(canTriggerFromEditableTarget(key('a'))).toBe(false);
    expect(canTriggerFromEditableTarget(key('Enter'))).toBe(false);
    expect(canTriggerFromEditableTarget(key('ArrowLeft'))).toBe(false);
  });

  it('allows modified command chords inside the editor', () => {
    expect(canTriggerFromEditableTarget(key('s', { metaKey: true }))).toBe(true);
  });
});
