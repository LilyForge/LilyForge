// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Turning pages in single-page layout: from the pane's own keys, from the toolbar, and without the
 * editor-sync highlight turning a hand-turned page straight back.
 */

import { beforeEach, describe, expect, it } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { IDockviewPanelProps } from 'dockview-react';
import type { build, buildQueue } from '@lilyforge/lilybridge-client';

import { DEFAULT_PREVIEW_SESSION, usePreviewStore } from '../previewStore.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { useTargetStore } from '../../stores/targetStore.js';
import { PreviewPanel } from '../PreviewPanel.js';
import { PreviewPages } from './PreviewPages.js';

const ARTIFACTS = [1, 2, 3].map((page) => ({
  id: `page-${String(page)}`,
  format: 'svg',
  kind: { kind: 'score' },
})) as unknown as build.ArtifactHandleDto[];

const shownPage = (): number => usePreviewStore.getState().session.scrollPosition.page;

function renderPages(): HTMLElement {
  render(
    <PreviewPages
      artifacts={ARTIFACTS}
      buildId="build-1"
      client={undefined}
      lsp={undefined}
      projectRoot="/scores"
      groupId="group-1"
    />,
  );
  return screen.getByRole('region', { name: 'Score pages' });
}

beforeEach(() => {
  useTargetStore.getState().reset();
  useBuildStore.setState({ history: [] });
  usePreviewStore.setState({
    session: { ...DEFAULT_PREVIEW_SESSION, layoutMode: 'single' },
    highlightedRegions: [],
  });
});

describe('single-page layout', () => {
  it('turns pages with the page, arrow, Home and End keys, within the score', () => {
    const pane = renderPages();
    expect(pane).toHaveAttribute('tabindex', '0');

    fireEvent.keyDown(pane, { key: 'PageDown' });
    expect(shownPage()).toBe(2);
    fireEvent.keyDown(pane, { key: 'ArrowRight' });
    expect(shownPage()).toBe(3);
    fireEvent.keyDown(pane, { key: 'PageDown' });
    expect(shownPage()).toBe(3);
    fireEvent.keyDown(pane, { key: 'Home' });
    expect(shownPage()).toBe(1);
    fireEvent.keyDown(pane, { key: 'ArrowLeft' });
    expect(shownPage()).toBe(1);
    fireEvent.keyDown(pane, { key: 'End' });
    expect(shownPage()).toBe(3);
  });

  it('follows a new highlight once, and leaves a page the user turned to', () => {
    usePreviewStore.setState({
      session: { ...DEFAULT_PREVIEW_SESSION, layoutMode: 'single', syncEnabled: true },
    });
    const pane = renderPages();

    act(() => {
      usePreviewStore
        .getState()
        .setHighlightedRegions([{ 'artifact-index': 2, 'element-index': 0 }]);
    });
    expect(shownPage()).toBe(3);

    fireEvent.keyDown(pane, { key: 'Home' });
    expect(shownPage()).toBe(1);
  });

  it('offers previous and next in the toolbar, disabled at either end', async () => {
    useBuildStore.setState({
      history: [
        { id: 'build-1', outcome: { artifacts: ARTIFACTS } },
      ] as unknown as buildQueue.BuildHistoryEntryDto[],
    });
    const user = userEvent.setup();
    render(<PreviewPanel {...({} as IDockviewPanelProps)} />);
    // The panel restores its persisted layout on mount, so single page is chosen the way a user
    // chooses it. The option is a glyph; its name is still the words.
    const single = screen.getByRole('radio', { name: 'Single page' });
    await user.click(single);
    expect(single).toBeChecked();

    expect(screen.getByText('1 / 3')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Previous page' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Next page' }));
    expect(screen.getByText('2 / 3')).toBeInTheDocument();
  });
});
