// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { EmptyState } from './EmptyState.js';

describe('EmptyState', () => {
  it('renders the message, and the hint and action only when given', () => {
    const { rerender } = render(<EmptyState message="No build yet" />);
    expect(screen.getByText('No build yet')).toBeInTheDocument();
    expect(document.querySelector('.lf-empty-state__hint')).toBeNull();
    expect(document.querySelector('.lf-empty-state__action')).toBeNull();

    rerender(
      <EmptyState message="No build yet" hint="Run a build to see output" action={<button type="button">Build</button>} />,
    );
    expect(screen.getByText('Run a build to see output')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Build' })).toBeInTheDocument();
  });

  it('hides its icon from assistive technology, which the message already speaks for', () => {
    const { container } = render(<EmptyState icon="hammer" message="No build yet" />);
    const icon = container.querySelector('.lf-empty-state__icon');
    expect(icon).not.toBeNull();
    expect(icon).toHaveAttribute('aria-hidden', 'true');
  });

  it('carries its tone and variant as data/class hooks rather than inline styling', () => {
    const { container } = render(<EmptyState message="Analysis failed" tone="error" variant="inline" />);
    const root = container.querySelector('.lf-empty-state');
    expect(root).toHaveAttribute('data-tone', 'error');
    expect(root).toHaveClass('lf-empty-state--inline');
  });

  it('defaults to the neutral, whole-panel form', () => {
    const { container } = render(<EmptyState message="Nothing here" />);
    const root = container.querySelector('.lf-empty-state');
    expect(root).toHaveAttribute('data-tone', 'neutral');
    expect(root).toHaveClass('lf-empty-state--panel');
  });

  it('has no axe violations', async () => {
    const { container } = render(
      <EmptyState icon="eye" message="No build yet" hint="Run a build" action={<button type="button">Build</button>} />,
    );
    const results = await axe.run(container);
    expect(results.violations).toEqual([]);
  });
});
