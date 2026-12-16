// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi, beforeEach } from 'vitest';
import type { DockviewApi } from 'dockview-react';
import { focusWorkbenchPanel } from './actions.js';
import { setActiveDockviewApi } from './dockviewApiRegistry.js';

function mockApi(panels: Record<string, { api: { setActive: ReturnType<typeof vi.fn> } }>) {
  const addPanel = vi.fn();
  const api = {
    getPanel: vi.fn((id: string) => panels[id]),
    addPanel,
  } as unknown as DockviewApi;
  return { api, addPanel };
}

describe('focusWorkbenchPanel', () => {
  beforeEach(() => {
    setActiveDockviewApi(undefined);
  });

  it('does nothing when no Dockview instance is mounted yet', () => {
    expect(() => { focusWorkbenchPanel('search'); }).not.toThrow();
  });

  it('activates an already-open panel instead of creating a duplicate (idempotent)', () => {
    const setActive = vi.fn();
    const { api, addPanel } = mockApi({ search: { api: { setActive } } });
    setActiveDockviewApi(api);

    focusWorkbenchPanel('search');
    focusWorkbenchPanel('search');

    expect(setActive).toHaveBeenCalledTimes(2);
    expect(addPanel).not.toHaveBeenCalled();
  });

  it('reopens a closed panel at its default placement, then does not reopen it again', () => {
    const setActive = vi.fn();
    const panels: Record<string, { api: { setActive: typeof setActive } }> = {};
    const { api, addPanel } = mockApi(panels);
    addPanel.mockImplementation(() => {
      panels.grobInspector = { api: { setActive } };
    });
    setActiveDockviewApi(api);

    focusWorkbenchPanel('grobInspector');
    expect(addPanel).toHaveBeenCalledTimes(1);
    expect(addPanel).toHaveBeenCalledWith(
      expect.objectContaining({ id: 'grobInspector', component: 'grobInspector' }),
    );

    focusWorkbenchPanel('grobInspector');
    expect(addPanel).toHaveBeenCalledTimes(1);
    expect(setActive).toHaveBeenCalledTimes(1);
  });
});
