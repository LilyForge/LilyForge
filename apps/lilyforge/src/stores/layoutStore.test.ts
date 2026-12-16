// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { DEFAULT_LAYOUT_STATE, parseLayoutState, useLayoutStore } from './layoutStore.js';
import type { BridgeClient } from '../bridge/client.js';

describe('parseLayoutState', () => {
  it('falls back to the default for null, undefined, and non-object values (corrupt-state fallback)', () => {
    expect(parseLayoutState(null)).toEqual(DEFAULT_LAYOUT_STATE);
    expect(parseLayoutState(undefined)).toEqual(DEFAULT_LAYOUT_STATE);
    expect(parseLayoutState('not an object')).toEqual(DEFAULT_LAYOUT_STATE);
    expect(parseLayoutState(42)).toEqual(DEFAULT_LAYOUT_STATE);
  });

  it('falls back field-by-field for a partially corrupt value, rather than discarding the whole thing', () => {
    const result = parseLayoutState({ theme: 'not-a-real-theme', locale: 'it', panels: { a: 1 } });
    expect(result.theme).toBe('light'); // the documented default
    expect(result.locale).toBe('it'); // still trusted: a valid string
    expect(result.panels).toEqual({ a: 1 });
  });

  it('round-trips a well-formed value exactly', () => {
    const value = {
      theme: 'dark',
      locale: 'en',
      panels: { grid: 'serialized' },
      keybindings: { 'build.start': 'mod+shift+b' },
      paletteRecent: ['build.start'],
      previewSessions: { '': { zoom: 1.5 } },
      lastWorkbenchPresetId: 'authoring',
      onboardingSeen: true,
    };
    expect(parseLayoutState(value)).toEqual(value);
  });

  it('restores an installed theme, keeping only properties and values a theme may set', () => {
    const restored = parseLayoutState({
      theme: 'dark',
      installedTheme: {
        id: 'nord/dark',
        properties: {
          '--color-accent': '#88c0d0',
          '--shadow-color': '#00000080',
          '--color-surface-app': 'url(https://example.invalid/x.png)',
          '--font-family-mono': '#ffffff',
          'color-accent': '#ffffff',
        },
      },
    });
    expect(restored.installedTheme).toEqual({
      id: 'nord/dark',
      properties: { '--color-accent': '#88c0d0', '--shadow-color': '#00000080' },
    });
    expect(parseLayoutState({ theme: 'dark' }).installedTheme).toBeUndefined();
    expect(parseLayoutState({ installedTheme: { id: 7 } }).installedTheme).toBeUndefined();
  });

  /** Absent in every session written
   * before the field existed, and restoring as `false` is the honest reading — this user has not seen the
   * first-run route yet, so they are shown it once. */
  it('reads a missing onboardingSeen as not yet seen', () => {
    expect(parseLayoutState({ theme: 'dark' }).onboardingSeen).toBe(false);
    expect(parseLayoutState({ onboardingSeen: 'yes' }).onboardingSeen).toBe(false);
    expect(parseLayoutState({ onboardingSeen: true }).onboardingSeen).toBe(true);
  });

  it('defaults previewSessions to an empty record when absent or malformed ', () => {
    expect(parseLayoutState({ theme: 'dark' }).previewSessions).toEqual({});
    expect(parseLayoutState({ previewSessions: 'not a record' }).previewSessions).toEqual({});
    expect(parseLayoutState({ previewSessions: ['not', 'a', 'record'] }).previewSessions).toEqual({});
  });

  it('defaults lastWorkbenchPresetId to undefined when absent or malformed (245, additive field)', () => {
    expect(parseLayoutState({ theme: 'dark' }).lastWorkbenchPresetId).toBeUndefined();
    expect(parseLayoutState({ lastWorkbenchPresetId: 42 }).lastWorkbenchPresetId).toBeUndefined();
    expect(parseLayoutState({ lastWorkbenchPresetId: 'debugging' }).lastWorkbenchPresetId).toBe('debugging');
  });
});

function mockClient() {
  const request = vi.fn().mockResolvedValue(undefined);
  return { client: { request } as unknown as BridgeClient, request };
}

describe('useLayoutStore', () => {
  it('setTheme updates state immediately and persists via project/save-session', () => {
    const { client, request } = mockClient();
    useLayoutStore.getState().setTheme('dark', client);
    expect(useLayoutStore.getState().state.theme).toBe('dark');

    expect(request).toHaveBeenCalledTimes(1);
    const [method, params] = request.mock.calls[0] as [string, { layout?: { theme?: string } }];
    expect(method).toBe('project/save-session');
    expect(params.layout?.theme).toBe('dark');
  });

  it('setTheme with no bridge client still updates local state (no project restored yet)', () => {
    useLayoutStore.getState().setTheme('high-contrast', undefined);
    expect(useLayoutStore.getState().state.theme).toBe('high-contrast');
  });

  it('hydrate(null) resets to the default and marks restoredFromDefault', () => {
    useLayoutStore.getState().setTheme('dark', undefined);
    useLayoutStore.getState().hydrate(null);
    expect(useLayoutStore.getState().state).toEqual(DEFAULT_LAYOUT_STATE);
    expect(useLayoutStore.getState().restoredFromDefault).toBe(true);
  });

  it('hydrate with a real persisted value restores it and clears restoredFromDefault', () => {
    useLayoutStore.getState().hydrate({ theme: 'dark', locale: 'en', panels: null });
    expect(useLayoutStore.getState().state.theme).toBe('dark');
    expect(useLayoutStore.getState().restoredFromDefault).toBe(false);
  });

  it('markPanelsCorrupt is a one-way flag for this session', () => {
    expect(useLayoutStore.getState().panelsCorrupt).toBe(false);
    useLayoutStore.getState().markPanelsCorrupt();
    expect(useLayoutStore.getState().panelsCorrupt).toBe(true);
  });

  it('setKeybinding records an override, and undefined removes it', () => {
    const { client } = mockClient();
    useLayoutStore.getState().setKeybinding('build.start', 'mod+shift+b', client);
    expect(useLayoutStore.getState().state.keybindings['build.start']).toBe('mod+shift+b');
    useLayoutStore.getState().setKeybinding('build.start', undefined, client);
    expect(useLayoutStore.getState().state.keybindings['build.start']).toBeUndefined();
  });

  it('recordRecentCommand moves a repeated id to the front instead of duplicating it', () => {
    const { client } = mockClient();
    useLayoutStore.getState().recordRecentCommand('a', client);
    useLayoutStore.getState().recordRecentCommand('b', client);
    useLayoutStore.getState().recordRecentCommand('a', client);
    expect(useLayoutStore.getState().state.paletteRecent).toEqual(['a', 'b']);
  });

  it('setPreviewSession stores an opaque value per entry key and persists it', () => {
    const { client, request } = mockClient();
    useLayoutStore.getState().setPreviewSession('', { zoom: 2, fitMode: 'width' }, client);
    expect(useLayoutStore.getState().state.previewSessions['']).toEqual({
      zoom: 2,
      fitMode: 'width',
    });
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('setLastWorkbenchPreset records the applied preset id, and undefined clears it', () => {
    const { client } = mockClient();
    useLayoutStore.getState().setLastWorkbenchPreset('debugging', client);
    expect(useLayoutStore.getState().state.lastWorkbenchPresetId).toBe('debugging');
    useLayoutStore.getState().setLastWorkbenchPreset(undefined, client);
    expect(useLayoutStore.getState().state.lastWorkbenchPresetId).toBeUndefined();
  });
});
