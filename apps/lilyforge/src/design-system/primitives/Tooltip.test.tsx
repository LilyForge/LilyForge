// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Tooltip } from './Tooltip.js';
import { Button } from './Button.js';

describe('Tooltip', () => {
  it('appears on keyboard focus, not only on hover, and describes the trigger', async () => {
    const user = userEvent.setup();
    render(
      <Tooltip content="Build the current score" delay={0}>
        <Button>Build</Button>
      </Tooltip>,
    );

    await user.tab();
    expect(await screen.findByRole('tooltip')).toHaveTextContent('Build the current score');
    expect(screen.getByRole('button', { name: 'Build' })).toHaveAccessibleDescription(
      'Build the current score',
    );
  });
});
