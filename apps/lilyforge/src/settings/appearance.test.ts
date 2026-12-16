// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { DEFAULT_LAYOUT_STATE, useLayoutStore } from '../stores/layoutStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useThemeStore } from '../stores/themeStore.js';
import { applyAppearanceSettings, reapplyInstalledTheme, setTheme } from './appearance.js';

const NORD_DARK = {
  id: 'nord/dark',
  family: 'nord',
  'family-name': 'Nord',
  name: 'Nord Dark',
  base: 'dark' as const,
  properties: { '--color-accent': '#88c0d0' },
};

function listOf(...themes: (typeof NORD_DARK)[]) {
  return { themes, problems: [], directory: '/config/themes' };
}

beforeEach(() => {
  useLayoutStore.setState({ state: DEFAULT_LAYOUT_STATE });
  useThemeStore.setState({ status: 'idle', list: listOf() });
  useSettingsStore.setState({ settings: null });
});

describe('installed themes as the appearance.theme setting', () => {
  it('applies an installed theme over its base', () => {
    useThemeStore.setState({ status: 'ready', list: listOf(NORD_DARK) });
    setTheme('nord/dark', undefined);
    const { state } = useLayoutStore.getState();
    expect(state.theme).toBe('dark');
    expect(state.installedTheme).toEqual({ id: 'nord/dark', properties: { '--color-accent': '#88c0d0' } });

    setTheme('light', undefined);
    expect(useLayoutStore.getState().state.theme).toBe('light');
    expect(useLayoutStore.getState().state.installedTheme).toBeUndefined();
  });

  it('keeps the cached copy on screen until the list arrives, then falls back to the base once removed', () => {
    useLayoutStore.getState().setTheme('dark', undefined, { id: 'nord/dark', properties: { '--color-accent': '#88c0d0' } });
    setTheme('nord/dark', undefined);
    expect(useLayoutStore.getState().state.installedTheme?.id).toBe('nord/dark');

    useThemeStore.setState({ status: 'ready', list: listOf() });
    reapplyInstalledTheme(undefined);
    expect(useLayoutStore.getState().state.theme).toBe('dark');
    expect(useLayoutStore.getState().state.installedTheme).toBeUndefined();
  });

  it('re-applies a re-installed theme with its new colours', () => {
    useThemeStore.setState({ status: 'ready', list: listOf(NORD_DARK) });
    setTheme('nord/dark', undefined);
    useThemeStore.setState({
      list: listOf({ ...NORD_DARK, properties: { '--color-accent': '#81a1c1' } }),
    });
    reapplyInstalledTheme(undefined);
    expect(useLayoutStore.getState().state.installedTheme?.properties).toEqual({ '--color-accent': '#81a1c1' });
  });

  it('lists the installed themes at start-up when the setting names one', async () => {
    const request = vi.fn().mockImplementation((method: string) =>
      method === 'themes/list' ? Promise.resolve(listOf(NORD_DARK)) : Promise.resolve(undefined),
    );
    useSettingsStore.setState({
      settings: {
        value: { appearance: { theme: 'nord/dark' } },
        origins: [{ key: 'appearance.theme', layer: 'user' }],
      } as never,
    });
    applyAppearanceSettings({ request } as never);
    await vi.waitFor(() => {
      expect(useLayoutStore.getState().state.installedTheme?.id).toBe('nord/dark');
    });
    expect(request).toHaveBeenCalledWith('themes/list', undefined);
    expect(useLayoutStore.getState().state.theme).toBe('dark');
  });
});
