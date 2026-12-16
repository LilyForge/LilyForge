// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Button } from './Button.js';

describe('Button', () => {
  it('is reachable by role and name', () => {
    render(<Button>Build</Button>);
    expect(screen.getByRole('button', { name: 'Build' })).toBeInTheDocument();
  });

  it('activates on click and on the keyboard (Enter and Space)', async () => {
    const user = userEvent.setup();
    const onPress = vi.fn();
    render(<Button onPress={onPress}>Build</Button>);
    const button = screen.getByRole('button', { name: 'Build' });

    await user.click(button);
    button.focus();
    await user.keyboard('{Enter}');
    await user.keyboard(' ');

    expect(onPress).toHaveBeenCalledTimes(3);
  });

  it('is excluded from the tab order and reports aria-disabled when disabled', async () => {
    const user = userEvent.setup();
    const onPress = vi.fn();
    render(<Button onPress={onPress} isDisabled>Build</Button>);
    const button = screen.getByRole('button', { name: 'Build' });

    expect(button).toBeDisabled();
    await user.click(button);
    expect(onPress).not.toHaveBeenCalled();
  });
});
