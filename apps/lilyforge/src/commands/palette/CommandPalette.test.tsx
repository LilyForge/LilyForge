// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi, beforeEach, afterEach } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { CommandPalette } from './CommandPalette.js';
import { registerCommand, unregisterCommand } from '../registry/index.js';
import { useLayoutStore, DEFAULT_LAYOUT_STATE } from '../../stores/layoutStore.js';

describe('CommandPalette', () => {
  const run = vi.fn();

  beforeEach(() => {
    useLayoutStore.setState({ state: DEFAULT_LAYOUT_STATE });
    registerCommand({ id: 'test.alpha', label: 'Alpha Command', category: 'Test', run });
    registerCommand({ id: 'test.beta', label: 'Beta Command', category: 'Test', run: vi.fn() });
  });

  afterEach(() => {
    unregisterCommand('test.alpha');
    unregisterCommand('test.beta');
    run.mockClear();
  });

  it('opens on Ctrl/Cmd+Shift+P, filters by query, and runs the clicked command', async () => {
    const user = userEvent.setup();
    render(<CommandPalette />);

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    await user.keyboard('{Control>}{Shift>}P{/Shift}{/Control}');
    expect(await screen.findByRole('dialog')).toBeInTheDocument();
    expect(screen.getByRole('option', { name: /Alpha Command/ })).toBeInTheDocument();
    expect(screen.getByRole('option', { name: /Beta Command/ })).toBeInTheDocument();

    await user.type(screen.getByRole('textbox'), 'Alpha');
    expect(screen.getByRole('option', { name: /Alpha Command/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /Beta Command/ })).not.toBeInTheDocument();

    await user.click(screen.getByRole('option', { name: /Alpha Command/ }));
    expect(run).toHaveBeenCalledOnce();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('a second Ctrl/Cmd+Shift+P closes an already-open palette', async () => {
    const user = userEvent.setup();
    render(<CommandPalette />);

    await user.keyboard('{Control>}{Shift>}P{/Shift}{/Control}');
    expect(await screen.findByRole('dialog')).toBeInTheDocument();

    await user.keyboard('{Control>}{Shift>}P{/Shift}{/Control}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});
