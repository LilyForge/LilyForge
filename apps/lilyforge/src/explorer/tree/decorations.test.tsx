// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { projectFileChanged } from '@lilyforge/lilybridge-client';
import { FileDecoration } from './decorations.js';

type ProjectFileDto = projectFileChanged.ProjectFileDto;

function file(overrides: Partial<ProjectFileDto> = {}): ProjectFileDto {
  return {
    path: 'score.ly',
    'is-entry-point': false,
    'vcs-status': 'clean',
    ...overrides,
  } as ProjectFileDto;
}

describe('FileDecoration', () => {
  it('decorates nothing for a clean, non-entry-point file', () => {
    const { container } = render(<FileDecoration file={file()} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('makes the entry-point marker a button that builds that entry point', async () => {
    const user = userEvent.setup();
    const onBuild = vi.fn();
    render(<FileDecoration file={file({ 'is-entry-point': true })} onBuild={onBuild} />);

    await user.click(screen.getByRole('button', { name: 'Build score.ly' }));

    expect(onBuild).toHaveBeenCalledTimes(1);
  });

  it('falls back to a non-interactive badge when there is nothing to build through', () => {
    render(<FileDecoration file={file({ 'is-entry-point': true })} />);

    expect(screen.queryByRole('button')).toBeNull();
    expect(screen.getByRole('img', { name: 'Entry point' })).toBeInTheDocument();
  });

  it('keeps showing the VCS dot alongside the entry-point button', () => {
    render(
      <FileDecoration
        file={file({ 'is-entry-point': true, 'vcs-status': 'modified' })}
        onBuild={vi.fn()}
      />,
    );

    expect(screen.getByRole('button', { name: 'Build score.ly' })).toBeInTheDocument();
    expect(screen.getByTitle('Modified')).toBeInTheDocument();
  });
});
