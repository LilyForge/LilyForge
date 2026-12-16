// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { ContextMenu } from './ContextMenu.js';

describe('ContextMenu', () => {
  it('renders nothing until a position names where the pointer opened it', () => {
    render(<ContextMenu label="Score" items={[{ id: 'a', label: 'Inspect' }]} position={null} onClose={vi.fn()} />);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('invokes the chosen action and closes', async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    const onClose = vi.fn();
    render(
      <ContextMenu
        label="Score"
        items={[{ id: 'inspect', label: 'Inspect' }, { id: 'source', label: 'Go to source', onAction }]}
        position={{ clientX: 40, clientY: 60 }}
        onClose={onClose}
      />,
    );

    await user.click(await screen.findByRole('menuitem', { name: 'Go to source' }));

    expect(onAction).toHaveBeenCalledOnce();
    expect(onClose).toHaveBeenCalled();
  });

  it('closes on Escape without running an action', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    render(
      <ContextMenu
        label="Score"
        items={[{ id: 'inspect', label: 'Inspect' }]}
        position={{ clientX: 10, clientY: 10 }}
        onClose={onClose}
      />,
    );

    await screen.findByRole('menu');
    await user.keyboard('{Escape}');

    expect(onClose).toHaveBeenCalled();
  });
});
