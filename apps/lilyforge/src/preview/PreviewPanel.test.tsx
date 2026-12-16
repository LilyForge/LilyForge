// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Switching targets from the pane's own selector. A target with no output yet — never built, or
 * only ever failing — must leave the toolbar on screen, because the selector in it is the way
 * back to a target that does have something to show.
 */

import { afterEach, describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { IDockviewPanelProps } from 'dockview-react';
import type { buildQueue, targetList } from '@lilyforge/lilybridge-client';

import { PreviewPanel } from './PreviewPanel.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useTargetStore } from '../stores/targetStore.js';

const props = {} as IDockviewPanelProps;

const NO_BUILD = /No build with score output yet/;

function target(id: string, name: string): targetList.BuildTargetDto {
  return { id, name, entry: `${id}.ly`, available: true } as unknown as targetList.BuildTargetDto;
}

function build(targetId: string): buildQueue.BuildHistoryEntryDto {
  return {
    id: `build-${targetId}`,
    'target-id': targetId,
    outcome: { artifacts: [{ id: `svg-${targetId}`, format: 'svg', kind: { kind: 'score' } }] },
  } as unknown as buildQueue.BuildHistoryEntryDto;
}

/** The selector's trigger: its accessible name is the label plus the value it is showing. */
function selector(): HTMLElement {
  return screen.getByRole('button', { name: /Build target/ });
}

async function choose(name: string): Promise<void> {
  const user = userEvent.setup();
  await user.click(selector());
  await user.click(screen.getByRole('option', { name }));
}

afterEach(() => {
  useTargetStore.getState().reset();
  useBuildStore.setState({ history: [] });
});

describe('PreviewPanel, switching to a target with no output', () => {
  function twoTargets(pinned: string | null): void {
    useTargetStore.setState({
      targets: [target('score', 'Full score'), target('part', 'Violin part')],
      activeTargetId: 'score',
      pinnedTargetId: pinned,
    });
    useBuildStore.setState({ history: [build('score')] });
  }

  it.each([
    ['following the active target', null],
    ['pinned', 'score'],
  ])('keeps the selector, so the user can go back (%s)', async (_label, pinned) => {
    twoTargets(pinned);
    render(<PreviewPanel {...props} />);
    expect(screen.queryByText(NO_BUILD)).not.toBeInTheDocument();

    await choose('Violin part');
    expect(screen.getByText(NO_BUILD)).toBeInTheDocument();
    expect(selector()).toHaveTextContent('Violin part');

    await choose('Full score');
    expect(screen.queryByText(NO_BUILD)).not.toBeInTheDocument();
    expect(selector()).toHaveTextContent('Full score');
    // Thirty seconds, not Vitest's default five: each case renders the panel and opens the
    // selector's popover twice, finding both by accessible role, and on the slowest Linux
    // machine it runs on that takes just over five. Raised for these cases alone, so every
    // other test still fails fast if it hangs.
  }, 30_000);

  it('shows only the empty state when there is no other target to choose', () => {
    useTargetStore.setState({ targets: [target('score', 'Full score')], activeTargetId: 'score' });
    render(<PreviewPanel {...props} />);
    expect(screen.getByText(NO_BUILD)).toBeInTheDocument();
    expect(screen.queryByRole('button')).not.toBeInTheDocument();
  });
});
