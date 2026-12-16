// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Input } from './Input.js';

describe('Input', () => {
  it('associates its label with the field (accessible name)', () => {
    render(<Input label="Project name" />);
    expect(screen.getByRole('textbox', { name: 'Project name' })).toBeInTheDocument();
  });

  it('accepts typed input', async () => {
    const user = userEvent.setup();
    render(<Input label="Project name" />);
    const field = screen.getByRole('textbox', { name: 'Project name' });
    await user.type(field, 'My Score');
    expect(field).toHaveValue('My Score');
  });

  it('exposes a description and an error message to assistive technology', () => {
    render(<Input label="Project name" description="Shown in the title bar" errorMessage="Required" isInvalid />);
    const field = screen.getByRole('textbox', { name: 'Project name' });
    expect(field).toHaveAccessibleDescription(/Shown in the title bar/);
    expect(screen.getByText('Required')).toBeInTheDocument();
  });
});
