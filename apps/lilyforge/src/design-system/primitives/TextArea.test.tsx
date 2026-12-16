// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { TextArea } from './TextArea.js';

describe('TextArea', () => {
  it('associates its label with the field (accessible name)', () => {
    render(<TextArea label="Expression" />);
    expect(screen.getByRole('textbox', { name: 'Expression' })).toBeInTheDocument();
  });

  it('accepts typed, multi-line input', async () => {
    const user = userEvent.setup();
    render(<TextArea label="Expression" />);
    const field = screen.getByRole('textbox', { name: 'Expression' });
    await user.type(field, '(+ 1{Enter}2)');
    expect(field).toHaveValue('(+ 1\n2)');
  });

  it('exposes a description and an error message to assistive technology', () => {
    render(<TextArea label="Expression" description="A Scheme expression" errorMessage="Required" isInvalid />);
    const field = screen.getByRole('textbox', { name: 'Expression' });
    expect(field).toHaveAccessibleDescription(/A Scheme expression/);
    expect(screen.getByText('Required')).toBeInTheDocument();
  });
});
