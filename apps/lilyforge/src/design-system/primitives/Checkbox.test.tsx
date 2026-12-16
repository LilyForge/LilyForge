// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { Checkbox } from './Checkbox.js';

describe('Checkbox', () => {
  it('exposes its visible label as the control\'s accessible name', () => {
    render(<Checkbox label="Case-sensitive" />);
    expect(screen.getByRole('checkbox', { name: 'Case-sensitive' })).toBeInTheDocument();
  });

  it('toggles by pointer and by keyboard, reporting the new value', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Checkbox label="Regex" onChange={onChange} />);
    const box = screen.getByRole('checkbox', { name: 'Regex' });

    await user.click(box);
    expect(onChange).toHaveBeenLastCalledWith(true);

    // The space key is the whole reason this is `react-aria-components` and not a styled `<div>`:
    // a hand-rolled box has to implement this, and silently not implementing it is the usual way a
    // custom checkbox becomes keyboard-unusable.
    box.focus();
    await user.keyboard(' ');
    expect(onChange).toHaveBeenCalledTimes(2);
  });

  it('reports checked state to assistive technology, not only as a drawn mark', () => {
    render(<Checkbox label="Auto-build" isSelected />);
    expect(screen.getByRole('checkbox', { name: 'Auto-build' })).toBeChecked();
  });

  it('is nameable without a visible label, for a column of row-select boxes', () => {
    render(<Checkbox aria-label="Select NoteHead" />);
    expect(screen.getByRole('checkbox', { name: 'Select NoteHead' })).toBeInTheDocument();
    // No stray empty label element left reserving space beside the box.
    expect(document.querySelector('.lf-checkbox__label')).toBeNull();
  });

  it('does not toggle while disabled', async () => {
    const user = userEvent.setup();
    const onChange = vi.fn();
    render(<Checkbox label="Regex" isDisabled onChange={onChange} />);
    await user.click(screen.getByRole('checkbox', { name: 'Regex' }));
    expect(onChange).not.toHaveBeenCalled();
  });

  it('has no axe violations in either state', async () => {
    const { container } = render(
      <>
        <Checkbox label="Regex" />
        <Checkbox label="Case-sensitive" isSelected />
        <Checkbox label="Partial" isIndeterminate />
      </>,
    );
    const results = await axe.run(container);
    expect(results.violations).toEqual([]);
  });
});
