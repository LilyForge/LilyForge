// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import { useSettingsStore } from './settingsStore.js';
import type { BridgeClient } from '../bridge/client.js';

function mockClient(implementation: (...args: unknown[]) => unknown) {
  const request = vi.fn(implementation);
  return { client: { request } as unknown as BridgeClient, request };
}

describe('useSettingsStore', () => {
  it('load reports the resolved settings, unmodified', async () => {
    const settings = { origins: [], value: { position_encoding: 'utf-16' } };
    const { client, request } = mockClient(() => Promise.resolve(settings));

    await useSettingsStore.getState().load(client);

    const state = useSettingsStore.getState();
    expect(state.status).toBe('loaded');
    expect(state.settings).toEqual(settings);
    expect(request).toHaveBeenCalledWith('settings/get', undefined);
  });

  it('loadSchema stores the schema document', async () => {
    const schema = { type: 'object', properties: {} };
    const { client } = mockClient(() => Promise.resolve({ schema }));
    await useSettingsStore.getState().loadSchema(client);
    expect(useSettingsStore.getState().schema).toEqual(schema);
  });

  it('set posts to settings/set and returns true on success, refreshing settings', async () => {
    const updated = { origins: [{ key: 'log.level', layer: 'user' }], value: { log: { level: 'debug' } } };
    const { client, request } = mockClient(() => Promise.resolve(updated));

    const ok = await useSettingsStore.getState().set(client, 'log.level', 'debug');

    expect(ok).toBe(true);
    // The scope is part of every write — `user` is the
    // default, which is exactly what every write did before a scope could be named at all.
    expect(request).toHaveBeenCalledWith('settings/set', {
      key: 'log.level',
      value: 'debug',
      scope: 'user',
    });
    expect(useSettingsStore.getState().settings).toEqual(updated);
  });

  it('a write goes to the scope the form is on, not always to the user layer', async () => {
    const updated = { origins: [], value: {} };
    const { client, request } = mockClient(() => Promise.resolve(updated));
    useSettingsStore.getState().setScope('workspace');

    await useSettingsStore.getState().set(client, 'editor.tab-size', 4);

    expect(request).toHaveBeenCalledWith('settings/set', {
      key: 'editor.tab-size',
      value: 4,
      scope: 'workspace',
    });
    useSettingsStore.getState().setScope('user');
  });

  it('reset sends a null value, which the backend reads as "remove this key here"', async () => {
    const updated = { origins: [], value: {} };
    const { client, request } = mockClient(() => Promise.resolve(updated));

    const ok = await useSettingsStore.getState().reset(client, 'editor.tab-size');

    expect(ok).toBe(true);
    // `null`, not an omitted field and not a default value: TOML has no null to write, so this is
    // how "reset at this scope" is expressed on the wire.
    expect(request).toHaveBeenCalledWith('settings/set', {
      key: 'editor.tab-size',
      value: null,
      scope: 'user',
    });
  });

  it('set returns false and never touches settings when the backend rejects the value', async () => {
    const { BridgeRequestError } = await import('@lilyforge/lilybridge-client');
    const { client } = mockClient(() =>
      Promise.reject(new BridgeRequestError({ code: 'invalid-request', message: 'bad value' })),
    );
    useSettingsStore.setState({ settings: null });

    const ok = await useSettingsStore.getState().set(client, 'log.level', 'not-a-level');

    expect(ok).toBe(false);
    expect(useSettingsStore.getState().settings).toBeNull();
  });
});
