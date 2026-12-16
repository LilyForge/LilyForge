// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi, beforeEach } from 'vitest';
import type { DockviewApi } from 'dockview-react';
import {
  applyWorkbenchPreset,
  restoreUserWorkbenchLayout,
  resetDefaultWorkbenchLayout,
  clearWorkbenchPresetSession,
} from './presets.js';
import { setActiveDockviewApi } from './dockviewApiRegistry.js';
import { useLayoutStore, DEFAULT_LAYOUT_STATE } from '../../stores/layoutStore.js';
import { DEFAULT_PANEL_LAYOUT } from './layout.js';

function mockApi() {
  const setActive = vi.fn();
  const setSize = vi.fn();
  const panels: Record<string, { api: { setActive: typeof setActive } }> = {
    collisions: { api: { setActive } },
    grobInspector: { api: { setActive } },
    buildManager: { api: { setActive } },
    bottomPanel: { group: { api: { setSize } } } as unknown as { api: { setActive: typeof setActive } },
  };
  const toJSON = vi.fn(() => ({ snapshot: 'before-preset' }));
  const fromJSON = vi.fn();
  const clear = vi.fn();
  const addPanel = vi.fn();
  const api = {
    getPanel: vi.fn((id: string) => (id === 'bottomPanel' ? { group: { api: { setSize } } } : panels[id])),
    toJSON,
    fromJSON,
    clear,
    addPanel,
  } as unknown as DockviewApi;
  return { api, setActive, setSize, toJSON, fromJSON, clear, addPanel };
}

beforeEach(() => {
  setActiveDockviewApi(undefined);
  clearWorkbenchPresetSession();
  useLayoutStore.setState({ state: DEFAULT_LAYOUT_STATE, restoredFromDefault: true, panelsCorrupt: false });
});

describe('applyWorkbenchPreset', () => {
  it.each(['authoring', 'inspection', 'debugging'] as const)(
    'activates the %s preset panel and resizes the shared bottom group, without touching other state',
    (id) => {
      const { api, setActive, setSize } = mockApi();
      setActiveDockviewApi(api);

      applyWorkbenchPreset(id);

      expect(setActive).toHaveBeenCalled();
      expect(setSize).toHaveBeenCalledTimes(1);
      const [sizeArg] = setSize.mock.calls[0] as [{ height: number }];
      expect(typeof sizeArg.height).toBe('number');
      expect(useLayoutStore.getState().state.lastWorkbenchPresetId).toBe(id);
    },
  );

  it('is idempotent: applying the same preset twice does not add a duplicate panel', () => {
    const { api, addPanel } = mockApi();
    setActiveDockviewApi(api);

    applyWorkbenchPreset('debugging');
    applyWorkbenchPreset('debugging');

    expect(addPanel).not.toHaveBeenCalled();
  });

  it('does nothing when no Dockview instance is mounted yet', () => {
    expect(() => { applyWorkbenchPreset('authoring'); }).not.toThrow();
  });
});

describe('restoreUserWorkbenchLayout', () => {
  it('restores the exact pre-preset snapshot and clears the recorded preset id', () => {
    const { api, toJSON, fromJSON } = mockApi();
    setActiveDockviewApi(api);

    applyWorkbenchPreset('inspection');
    expect(toJSON).toHaveBeenCalledTimes(1);

    restoreUserWorkbenchLayout();

    expect(fromJSON).toHaveBeenCalledWith({ snapshot: 'before-preset' });
    expect(useLayoutStore.getState().state.lastWorkbenchPresetId).toBeUndefined();
  });

  it('falls back to the persisted session layout when no preset was applied this session', () => {
    const { api, fromJSON } = mockApi();
    setActiveDockviewApi(api);
    useLayoutStore.setState({
      state: { ...DEFAULT_LAYOUT_STATE, panels: { persisted: true } },
      restoredFromDefault: false,
      panelsCorrupt: false,
    });

    restoreUserWorkbenchLayout();

    expect(fromJSON).toHaveBeenCalledWith({ persisted: true });
  });
});

describe('resetDefaultWorkbenchLayout', () => {
  it('clears every panel and rebuilds exactly the startup layout, then persists it', () => {
    const { api, clear, addPanel, toJSON } = mockApi();
    setActiveDockviewApi(api);

    resetDefaultWorkbenchLayout();

    expect(clear).toHaveBeenCalledTimes(1);
    // `DEFAULT_PANEL_LAYOUT`, not `WORKBENCH_PANELS`: "reset to the default layout" means the
    // layout a fresh session opens, which is deliberately a subset of the panels that exist
    // (`shell/workbench/layout.ts`). The deferred ones stay closed until something opens them,
    // exactly as they would on a first run.
    expect(addPanel).toHaveBeenCalledTimes(DEFAULT_PANEL_LAYOUT.length);
    expect(addPanel.mock.calls.map(([options]) => (options as { id: string }).id)).toEqual(
      DEFAULT_PANEL_LAYOUT.map((placement) => placement.id),
    );
    expect(toJSON).toHaveBeenCalled();
    expect(useLayoutStore.getState().state.lastWorkbenchPresetId).toBeUndefined();
  });
});
