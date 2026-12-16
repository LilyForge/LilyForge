// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Menu } from './Menu.js';

describe('Menu', () => {
  it('opens on trigger press and invokes the selected action', async () => {
    const user = userEvent.setup();
    const onAction = vi.fn();
    render(
      <Menu
        label="File"
        items={[
          { id: 'open', label: 'Open…', onAction },
          { id: 'close', label: 'Close', isDisabled: true },
        ]}
      />,
    );

    await user.click(screen.getByRole('button', { name: 'File' }));
    await user.click(screen.getByRole('menuitem', { name: 'Open…' }));

    expect(onAction).toHaveBeenCalledOnce();
  });

  it('marks a disabled item as unavailable rather than hiding it', async () => {
    const user = userEvent.setup();
    render(<Menu label="File" items={[{ id: 'close', label: 'Close', isDisabled: true }]} />);
    await user.click(screen.getByRole('button', { name: 'File' }));
    expect(screen.getByRole('menuitem', { name: 'Close' })).toHaveAttribute('aria-disabled', 'true');
  });
});
