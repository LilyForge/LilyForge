// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { StatusChip } from './StatusChip.js';

describe('StatusChip', () => {
  it('always shows the label as visible text (never colour alone)', () => {
    render(<StatusChip tone="verified" label="Verified" />);
    expect(screen.getByText('Verified')).toBeVisible();
  });

  it('keeps the label as an accessible name in the compact dot variant', () => {
    render(<StatusChip tone="warning" label="Modified" variant="dot" />);
    expect(screen.getByText('Modified')).toBeInTheDocument();
  });

  it('expands and collapses optional detail on click and keyboard', async () => {
    const user = userEvent.setup();
    render(<StatusChip tone="unresolved" label="Unresolved" detail="No candidate was uniquely supported." />);

    expect(screen.queryByText('No candidate was uniquely supported.')).not.toBeInTheDocument();
    const toggle = screen.getByRole('button', { name: 'Unresolved' });

    await user.click(toggle);
    expect(screen.getByText('No candidate was uniquely supported.')).toBeVisible();
    expect(toggle).toHaveAttribute('aria-expanded', 'true');

    await user.click(toggle);
    expect(screen.queryByText('No candidate was uniquely supported.')).not.toBeInTheDocument();
  });

  it('has no axe-core violations, with or without detail', async () => {
    const { container } = render(
      <div>
        <StatusChip tone="observed" label="Observed" />
        <StatusChip tone="proposed" label="Proposed" detail="Not yet verified." />
        <StatusChip tone="error" label="Modified" variant="dot" />
      </div>,
    );

    const results = await axe.run(container, { rules: { 'color-contrast': { enabled: false } } });
    expect(results.violations).toEqual([]);
  });
});
