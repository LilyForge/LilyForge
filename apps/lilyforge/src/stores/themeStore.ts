// SPDX-License-Identifier: GPL-3.0-or-later

/** Thin UI state over the Rust-owned installed themes (`docs/THEMES.md`). */

import { create } from 'zustand';
import type {
  themeInstall,
  themeInstallResult,
  themeListResult,
  themeUninstall,
  themeUninstallResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

export type InstalledTheme = themeListResult.InstalledThemeDto;
export type ThemeProblem = themeListResult.ThemeProblemDto;
export type ThemeList = themeListResult.ThemeListResultDto;

export interface ThemeStore {
  status: 'idle' | 'loading' | 'ready' | 'error';
  list: ThemeList;
  load: (client: BridgeClient) => Promise<ThemeList>;
  install: (client: BridgeClient, source: string) => Promise<themeInstallResult.ThemeInstallResultDto>;
  uninstall: (client: BridgeClient, id: string) => Promise<themeUninstallResult.ThemeUninstallResultDto>;
}

const EMPTY_LIST: ThemeList = { themes: [], problems: [], directory: '' };

export const useThemeStore = create<ThemeStore>((set) => ({
  status: 'idle',
  list: EMPTY_LIST,
  load: async (client) => {
    set({ status: 'loading' });
    try {
      const list = await client.request<undefined, ThemeList>('themes/list', undefined);
      set({ status: 'ready', list });
      return list;
    } catch (error) {
      set({ status: 'error' });
      throw error;
    }
  },
  install: async (client, source) => {
    const result = await client.request<
      themeInstall.ThemeInstallParamsDto,
      themeInstallResult.ThemeInstallResultDto
    >('themes/install', { source });
    set({ status: 'ready', list: result.list });
    return result;
  },
  uninstall: async (client, id) => {
    const result = await client.request<
      themeUninstall.ThemeUninstallParamsDto,
      themeUninstallResult.ThemeUninstallResultDto
    >('themes/uninstall', { id });
    set({ status: 'ready', list: result.list });
    return result;
  },
}));

/** The installed theme `id` names, if it is installed. */
export function findInstalledTheme(id: string): InstalledTheme | undefined {
  return useThemeStore.getState().list.themes.find((theme) => theme.id === id);
}
