// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { NavRail, type NavRailGroup, type NavRailItem } from './NavRail.js';

const GROUPS: NavRailGroup[] = [
  { id: 'project', label: 'Project' },
  { id: 'authoring', label: 'Authoring' },
];

function items(onSelect: (id: string) => void): NavRailItem[] {
  return [
    { id: 'search', label: 'Search', group: 'project', icon: 'search', onSelect: () => { onSelect('search'); } },
    {
      id: 'editorArea',
      label: 'Editor',
      group: 'authoring',
      icon: 'file-code',
      isActive: true,
      onSelect: () => { onSelect('editorArea'); },
    },
  ];
}

describe('NavRail', () => {
  it('renders every item as a labelled, reachable button, grouped', () => {
    render(<NavRail ariaLabel="Workbench" groups={GROUPS} items={items(vi.fn())} />);
    expect(screen.getByRole('group', { name: 'Project' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Authoring' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Search' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Editor' })).toBeInTheDocument();
  });

  it('invokes onSelect and marks the active item pressed', async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    render(<NavRail ariaLabel="Workbench" groups={GROUPS} items={items(onSelect)} />);

    await user.click(screen.getByRole('button', { name: 'Search' }));
    expect(onSelect).toHaveBeenCalledWith('search');
    expect(screen.getByRole('button', { name: 'Editor' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Search' })).toHaveAttribute('aria-pressed', 'false');
  });

  it('omits an empty group entirely rather than rendering an empty heading', () => {
    render(
      <NavRail
        ariaLabel="Workbench"
        groups={[...GROUPS, { id: 'debugging', label: 'Debugging' }]}
        items={items(vi.fn())}
      />,
    );
    expect(screen.queryByRole('group', { name: 'Debugging' })).not.toBeInTheDocument();
  });

  it('has no axe-core violations', async () => {
    const { container } = render(<NavRail ariaLabel="Workbench" groups={GROUPS} items={items(vi.fn())} />);
    const results = await axe.run(container, { rules: { 'color-contrast': { enabled: false } } });
    expect(results.violations).toEqual([]);
  });
});
