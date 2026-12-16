// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Tabs } from './Tabs.js';

const ITEMS = [
  { id: 'output', label: 'Output', content: <p>Output content</p> },
  { id: 'problems', label: 'Problems', content: <p>Problems content</p> },
];

describe('Tabs', () => {
  it('shows the first tab selected and its panel visible', () => {
    render(<Tabs aria-label="Bottom panel" items={ITEMS} />);
    expect(screen.getByRole('tab', { name: 'Output' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('Output content')).toBeVisible();
  });

  it('moves focus and selection with the arrow keys, and activates on click', async () => {
    const user = userEvent.setup();
    render(<Tabs aria-label="Bottom panel" items={ITEMS} />);

    screen.getByRole('tab', { name: 'Output' }).focus();
    await user.keyboard('{ArrowRight}');

    expect(screen.getByRole('tab', { name: 'Problems' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByText('Problems content')).toBeVisible();

    await user.click(screen.getByRole('tab', { name: 'Output' }));
    expect(screen.getByRole('tab', { name: 'Output' })).toHaveAttribute('aria-selected', 'true');
  });
});
