// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, renderHook } from '@testing-library/react';
import { registerCommand, unregisterCommand } from '../registry/index.js';
import { useGlobalKeybindings } from './useGlobalKeybindings.js';

const COMMAND_ID = 'test.contextual-help';

afterEach(() => {
  unregisterCommand(COMMAND_ID);
});

describe('useGlobalKeybindings', () => {
  it('runs an F1 command when a textarea has focus', () => {
    const run = vi.fn();
    registerCommand({ id: COMMAND_ID, label: 'Contextual help', defaultKeybinding: 'f1', run });
    renderHook(() => { useGlobalKeybindings(); });

    const editorInput = document.createElement('textarea');
    document.body.append(editorInput);
    editorInput.focus();
    fireEvent.keyDown(editorInput, { key: 'F1' });

    expect(run).toHaveBeenCalledOnce();
  });

  it('does not steal a plain typing key from a textarea', () => {
    const run = vi.fn();
    registerCommand({ id: COMMAND_ID, label: 'Typing', defaultKeybinding: 'a', run });
    renderHook(() => { useGlobalKeybindings(); });

    const editorInput = document.createElement('textarea');
    document.body.append(editorInput);
    editorInput.focus();
    fireEvent.keyDown(editorInput, { key: 'a' });

    expect(run).not.toHaveBeenCalled();
  });
});
