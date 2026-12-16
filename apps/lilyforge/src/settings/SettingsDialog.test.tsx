// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Settings dialog as a person uses it: categories with translated labels, a search across every
 * setting, a change written at the chosen scope with its origin shown afterwards, a refusal shown
 * at the row, and the editor font chosen from the fonts the bridge lists.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import type { settings } from '@lilyforge/lilybridge-client';

import { BridgeClientProvider } from '../bridge/BridgeClientProvider.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useSettingsUiStore } from '../stores/settingsUiStore.js';
import { SettingsDialog } from './SettingsDialog.js';

function settingsDto(value: Record<string, unknown>, origins: settings.SettingOriginDto[] = []): settings.SettingsDto {
  return {
    value: {
      appearance: { theme: 'light' },
      editor: { 'font-size': 13, 'tab-size': 2, 'word-wrap': 'off', minimap: false, 'render-whitespace': false, 'font-ligatures': false },
      build: { 'auto-build-on-save': false },
      playback: { backend: 'synthesizer', speed: 100 },
      log: { level: 'info', format: 'compact' },
      watcher: { debounce_ms: 200, queue_capacity: 64 },
      position_encoding: 'utf-16',
      toolchain: {},
      documentation: {},
      ...value,
    },
    origins,
  } as unknown as settings.SettingsDto;
}

function mockClient(handlers: Record<string, (params: unknown) => unknown>) {
  const request = vi.fn((method: string, params: unknown) => {
    const handler = handlers[method];
    return handler ? Promise.resolve(handler(params)) : Promise.reject(new Error(`unmocked ${method}`));
  });
  return { client: { request, onEvent: () => () => undefined } as never, request };
}

function renderDialog(client: never) {
  return render(
    <BridgeClientProvider client={client}>
      <SettingsDialog />
    </BridgeClientProvider>,
  );
}

const { set: originalSet } = useSettingsStore.getState();

beforeEach(() => {
  useSettingsStore.setState({
    set: originalSet,
    status: 'loaded',
    settings: settingsDto({}),
    schema: { type: 'object', properties: {} },
    applies: [
      { key: 'editor.font-size', applies: 'immediate' },
      { key: 'log.level', applies: 'restart-application', 'user-only': true },
    ],
    scopes: ['user', 'workspace'],
    scope: 'user',
    error: null,
    fonts: null,
    fontsStatus: 'idle',
  });
  useSettingsUiStore.setState({ isOpen: true });
});

afterEach(() => {
  useSettingsUiStore.setState({ isOpen: false });
});

describe('SettingsDialog', () => {
  it('lists the categories and opens on Appearance with translated rows', () => {
    const { client } = mockClient({});
    renderDialog(client);
    const nav = screen.getByRole('navigation', { name: 'Settings categories' });
    for (const name of ['Appearance', 'Editor', 'Build', 'LilyPond', 'Playback', 'Documentation', 'Keyboard shortcuts', 'Advanced']) {
      expect(within(nav).getByRole('button', { name })).toBeInTheDocument();
    }
    expect(within(nav).queryByRole('button', { name: 'Other' })).toBeNull();
    expect(screen.getByRole('heading', { name: 'Appearance' })).toBeInTheDocument();
    expect(screen.getByRole('radio', { name: 'Dark' })).toBeInTheDocument();
  });

  it('finds a setting by its label across categories, and says when it applies', async () => {
    const user = userEvent.setup();
    const { client } = mockClient({});
    renderDialog(client);
    await user.type(screen.getByRole('searchbox', { name: 'Search settings' }), 'log level');
    expect(screen.getByRole('heading', { name: 'Results for “log level”' })).toBeInTheDocument();
    expect(screen.getAllByText('Log level').length).toBeGreaterThan(0);
    expect(screen.getByText('Restart LilyForge')).toBeInTheDocument();
    expect(screen.queryByText('Colour theme')).toBeNull();
  });

  it('offers for one project only the settings a project may hold', async () => {
    const user = userEvent.setup();
    useSettingsStore.setState({ scope: 'workspace' });
    useProjectStore.setState({ project: { root: '/project' } as never });
    const { client } = mockClient({});
    renderDialog(client);
    await user.type(screen.getByRole('searchbox', { name: 'Search settings' }), 'log');
    expect(screen.queryByText('Log level')).toBeNull();
    useProjectStore.setState({ project: null });
  });

  it('writes a change at the chosen scope and then marks it modified', async () => {
    const user = userEvent.setup();
    const { client, request } = mockClient({
      'settings/set': () =>
        settingsDto(
          { editor: { 'font-size': 13, 'tab-size': 2, 'word-wrap': 'off', minimap: true, 'render-whitespace': false } },
          [{ key: 'editor.minimap', layer: 'user' }],
        ),
    });
    renderDialog(client);
    await user.click(screen.getByRole('button', { name: /^Editor/ }));
    await user.click(screen.getByRole('switch', { name: 'Minimap' }));
    expect(request).toHaveBeenCalledWith('settings/set', { key: 'editor.minimap', value: true, scope: 'user' });
    expect(await screen.findByText('Modified')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reset Minimap' })).toBeInTheDocument();
  });

  it('shows the backend refusal at the row', async () => {
    const user = userEvent.setup();
    const { client } = mockClient({});
    useSettingsStore.setState({
      set: vi.fn(() => {
        useSettingsStore.setState({ error: { message: 'must be between 6 and 72 points' } as never });
        return Promise.resolve(false);
      }),
    });
    renderDialog(client);
    await user.click(screen.getByRole('button', { name: /^Editor/ }));
    await user.click(screen.getByRole('switch', { name: 'Wrap long lines' }));
    expect(await screen.findByRole('alert')).toHaveTextContent('must be between 6 and 72 points');
  });

  it('lists monospaced installed fonts and writes the one chosen', async () => {
    const user = userEvent.setup();
    const { client, request } = mockClient({
      'settings/fonts': () => ({
        families: [
          { name: 'Fira Code', monospaced: true, ligatures: true },
          { name: 'Helvetica', monospaced: false, ligatures: false },
          { name: 'Menlo', monospaced: true, ligatures: false },
        ],
      }),
      'settings/set': () => settingsDto({}, []),
    });
    renderDialog(client);
    await user.click(screen.getByRole('button', { name: /^Editor/ }));
    const list = await screen.findByRole('listbox', { name: 'Font' });
    expect(await within(list).findByRole('option', { name: /Fira Code/ })).toBeInTheDocument();
    expect(within(list).queryByRole('option', { name: /Helvetica/ })).toBeNull();
    expect(within(list).getByRole('option', { name: 'Workbench default' })).toHaveAttribute('aria-selected', 'true');

    await user.click(within(list).getByRole('option', { name: /Menlo/ }));
    expect(request).toHaveBeenCalledWith('settings/set', { key: 'editor.font-family', value: 'Menlo', scope: 'user' });

    await user.click(screen.getByRole('switch', { name: 'All fonts' }));
    expect(within(list).getByRole('option', { name: /Helvetica/ })).toBeInTheDocument();
  });

  it('warns when the configured font is not installed', async () => {
    const { client } = mockClient({ 'settings/fonts': () => ({ families: [{ name: 'Menlo', monospaced: true, ligatures: false }] }) });
    useSettingsStore.setState({
      settings: settingsDto(
        { editor: { 'font-size': 13, 'font-family': 'Operator Mono', 'tab-size': 2 } },
        [{ key: 'editor.font-family', layer: 'workspace' }],
      ),
    });
    renderDialog(client);
    await userEvent.setup().click(screen.getByRole('button', { name: /^Editor/ }));
    expect(await screen.findByText(/is not installed on this computer/)).toBeInTheDocument();
    // Set in the workspace while this computer's scope is being edited: said, not marked modified.
    expect(screen.getByText('Set for this project')).toBeInTheDocument();
  });
});
