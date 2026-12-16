// SPDX-License-Identifier: GPL-3.0-or-later

import { create } from 'zustand';
import type { settings, settingsFontsResult, settingsSchema } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

/**
 * The resolved workbench settings (`settings/get`), the JSON Schema `settings/schema` reports, and
 * the writes that change them.
 *
 * The schema and the resolved value are fetched independently — two bridge methods with different
 * cost and change profiles: the schema never changes at runtime, the resolved value changes every
 * time a setting is written — so `settings/SettingsDialog.tsx` reads both fields of this one store rather
 * than two.
 *
 * # What it holds
 *
 * - The projected type is the **workbench's**, not `lilycore::config::CoreConfig`, so the form can
 *   show appearance, editor, build and toolchain settings rather than three infrastructure areas.
 * - A write names its **scope**. Every write used to land in the user layer whatever origin the
 *   form displayed, because `settings/set` had no layer parameter at all.
 * - Every setting says **when it takes effect**, from the backend's own classification, so a user
 *   who changes one and sees nothing happen can tell a slow setting from a broken one.
 */
export interface SettingsStore {
  status: 'idle' | 'loading' | 'loaded' | 'error';
  settings: settings.SettingsDto | null;
  schema: settingsSchema.SettingsSchemaDto['schema'] | null;
  /** When each setting takes effect, by dotted key. */
  applies: settingsSchema.SettingAppliesDto[];
  /** The layers this application can write, in ascending precedence. */
  scopes: string[];
  /** Which layer the form writes to. `user` until the user says otherwise, matching what every
   * write did before a scope could be named at all. */
  scope: string;
  error: BridgeRequestError | null;
  /** The installed font families (`settings/fonts`), once asked for; `null` until then. */
  fonts: settingsFontsResult.FontFamilyDto[] | null;
  fontsStatus: 'idle' | 'loading' | 'loaded' | 'error';
  load: (client: BridgeClient) => Promise<void>;
  /** Ask for the installed fonts; `refresh` scans the font folders again. */
  loadFonts: (client: BridgeClient, refresh?: boolean) => Promise<void>;
  loadSchema: (client: BridgeClient) => Promise<void>;
  setScope: (scope: string) => void;
  /** Set one dotted key at the current scope. Refuses (leaves state untouched beyond `error`) if
   * The backend rejects it — the "rejected inline, at the field, with the schema's own
   * validation message". */
  set: (client: BridgeClient, key: string, value: unknown) => Promise<boolean>;
  /** Remove one dotted key at the current scope, so the next layer down decides — *Reset at this
   * scope*. A `null` value is what the backend reads as a removal; TOML has no null to write. */
  reset: (client: BridgeClient, key: string) => Promise<boolean>;
}

/** When changing `key` takes effect, or `undefined` for a key the backend did not classify. */
export function appliesWhen(
  store: Pick<SettingsStore, 'applies'>,
  key: string,
): settingsSchema.SettingAppliesDto['applies'] | undefined {
  return store.applies.find((entry) => entry.key === key)?.applies;
}

export const useSettingsStore = create<SettingsStore>((set, get) => ({
  status: 'idle',
  settings: null,
  schema: null,
  applies: [],
  scopes: ['user'],
  scope: 'user',
  error: null,
  fonts: null,
  fontsStatus: 'idle',
  loadFonts: async (client, refresh = false) => {
    if (get().fontsStatus === 'loading') {
      return;
    }
    set({ fontsStatus: 'loading' });
    try {
      const result = await client.request<{ refresh: boolean }, settingsFontsResult.SettingsFontsDto>(
        'settings/fonts',
        { refresh },
      );
      set({ fonts: result.families, fontsStatus: 'loaded' });
    } catch {
      // Without the list the font control still works: the current family and a typed name.
      set({ fontsStatus: 'error' });
    }
  },
  load: async (client) => {
    set({ status: 'loading', error: null });
    try {
      const result = await client.request<undefined, settings.SettingsDto>(
        'settings/get',
        undefined,
      );
      set({ status: 'loaded', settings: result });
    } catch (error) {
      set({
        status: 'error',
        error: error instanceof BridgeRequestError ? error : null,
      });
    }
  },
  loadSchema: async (client) => {
    try {
      const result = await client.request<undefined, settingsSchema.SettingsSchemaDto>(
        'settings/schema',
        undefined,
      );
      set({ schema: result.schema, applies: result.applies, scopes: result.scopes });
    } catch (error) {
      set({ error: error instanceof BridgeRequestError ? error : null });
    }
  },
  setScope: (scope) => { set({ scope }); },

  set: async (client, key, value) => write(set, client, key, value, get().scope),

  // `null` is the removal, not a value: `settings/set` reads it as "remove this key at this
  // scope", because TOML has no null to write and "reset it here" is the operation a user wants
  // when they clear a field.
  reset: async (client, key) => write(set, client, key, null, get().scope),
}));

/** One `settings/set` call, shared by {@link SettingsStore.set} and {@link SettingsStore.reset}. */
async function write(
  set: (partial: Partial<SettingsStore>) => void,
  client: BridgeClient,
  key: string,
  value: unknown,
  scope: string,
): Promise<boolean> {
  try {
    const result = await client.request<
      { key: string; value: unknown; scope: string },
      settings.SettingsDto
    >('settings/set', { key, value, scope });
    set({ settings: result, error: null });
    return true;
  } catch (error) {
    set({ error: error instanceof BridgeRequestError ? error : null });
    return false;
  }
}
