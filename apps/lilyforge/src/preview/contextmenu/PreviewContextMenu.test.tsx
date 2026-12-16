// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { grobInspect } from '@lilyforge/lilybridge-client';
import { createMockBridgeClient } from '../../test/mockBridgeClient.js';
import { useGrobInspectorStore } from '../../grob-inspector/grobInspectorStore.js';
import { grobIdKey } from '../../grob/grobId.js';
import { PreviewContextMenu } from './PreviewContextMenu.js';
import type { PreviewContextTarget } from './previewContextTarget.js';

const NOTE_HEAD: grobInspect.GrobIdDto = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice', 'Staff'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

function target(overrides: Partial<PreviewContextTarget> = {}): PreviewContextTarget {
  return {
    artifactIndex: 0,
    elementIndex: 4,
    point: { x: 12.5, y: 30.25 },
    clientX: 100,
    clientY: 200,
    ...overrides,
  };
}

function renderMenu(
  client: ReturnType<typeof createMockBridgeClient> | undefined,
  contextTarget: PreviewContextTarget | null,
): void {
  render(
    <PreviewContextMenu
      target={contextTarget}
      page={2}
      buildId="build-1"
      client={client}
      lsp={undefined}
      projectRoot="/scores"
      groupId="group-1"
      onClose={vi.fn()}
    />,
  );
}

describe('PreviewContextMenu', () => {
  beforeEach(() => {
    useGrobInspectorStore.setState({
      buildId: null,
      results: [],
      selected: new Map(),
      details: new Map(),
      status: 'idle',
    });
  });

  it('hit-tests the pressed point on the previewed build and page', async () => {
    const request = vi.fn().mockResolvedValue({ grobs: [] });
    const client = createMockBridgeClient({ 'grob/hit-test': request });
    renderMenu(client, target());

    await screen.findByRole('menu');

    expect(request).toHaveBeenCalledWith({
      build: 'build-1',
      page: 2,
      point: { x: 12.5, y: 30.25 },
      radius: 1,
    });
  });

  it('reveals the chosen grob in the Grob Inspector’s own selection', async () => {
    const user = userEvent.setup();
    const client = createMockBridgeClient({
      'grob/hit-test': { grobs: [NOTE_HEAD] },
      'grob/inspect': {},
    });
    renderMenu(client, target());

    await user.click(await screen.findByRole('menuitem', { name: /NoteHead/ }));

    const store = useGrobInspectorStore.getState();
    expect(store.buildId).toBe('build-1');
    expect([...store.selected.keys()]).toEqual([grobIdKey(NOTE_HEAD)]);
  });

  it('still offers jump-to-source where a build carries no grob data at all', async () => {
    const client = createMockBridgeClient({ 'grob/hit-test': { grobs: [] } });
    renderMenu(client, target());

    expect(await screen.findByRole('menuitem', { name: 'Go to source' })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: /No grob data here/ })).toHaveAttribute(
      'aria-disabled',
      'true',
    );
  });

  it('degrades to an empty hit-test, not an error, when the request fails', async () => {
    const client = createMockBridgeClient({
      'grob/hit-test': () => {
        throw new Error('bridge is gone');
      },
    });
    renderMenu(client, target({ elementIndex: null }));

    expect(await screen.findByRole('menuitem', { name: /No grob data here/ })).toBeInTheDocument();
    expect(screen.getByRole('menuitem', { name: 'Open Grob Inspector' })).toBeInTheDocument();
  });

  it('renders nothing at all while closed', () => {
    renderMenu(createMockBridgeClient({}), null);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });
});
