// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Select } from './Select.js';

const ITEMS = [
  { id: 'light', label: 'Light' },
  { id: 'dark', label: 'Dark' },
  { id: 'high-contrast', label: 'High contrast' },
];

describe('Select', () => {
  it('opens on click and selects an option via the keyboard', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Select label="Theme" items={ITEMS} onChange={onChange} />);

    const trigger = screen.getByRole('button', { name: /Theme/ });
    await user.click(trigger);
    await user.keyboard('{ArrowDown}');
    await user.keyboard('{Enter}');

    expect(onChange).toHaveBeenCalled();
  });

  it('is reachable and operable by keyboard alone (Space opens, Escape closes)', async () => {
    const user = userEvent.setup();
    render(<Select label="Theme" items={ITEMS} />);
    await user.tab();
    expect(screen.getByRole('button', { name: /Theme/ })).toHaveFocus();

    await user.keyboard(' ');
    expect(screen.getByRole('listbox')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('listbox')).not.toBeInTheDocument();
  });
});
