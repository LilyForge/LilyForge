// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Switch } from './Switch.js';
import { SegmentedControl } from './SegmentedControl.js';

describe('Switch', () => {
  it('is a switch named by its label that flips by pointer and keyboard', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Switch aria-label="Minimap" onChange={onChange} />);
    const control = screen.getByRole('switch', { name: 'Minimap' });
    await user.click(control);
    expect(onChange).toHaveBeenLastCalledWith(true);
    control.focus();
    await user.keyboard(' ');
    expect(onChange).toHaveBeenCalledTimes(2);
  });
});

describe('SegmentedControl', () => {
  it('presses exactly the current option and reports a different one', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(
      <SegmentedControl
        aria-label="Indentation"
        options={[{ id: '2', label: '2' }, { id: '4', label: '4' }]}
        value="2"
        onChange={onChange}
      />,
    );
    expect(screen.getByRole('radio', { name: '2' })).toBeChecked();
    await user.click(screen.getByRole('radio', { name: '4' }));
    expect(onChange).toHaveBeenCalledWith('4');
    await user.click(screen.getByRole('radio', { name: '2' }));
    expect(onChange).toHaveBeenCalledTimes(1);
  });
});
