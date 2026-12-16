// SPDX-License-Identifier: GPL-3.0-or-later

import { create } from 'zustand';
import type { BridgeClient } from '../bridge/client.js';

/** The three themes the design requires. Every installed theme is layered over one of them. */
export type Theme = 'light' | 'dark' | 'high-contrast';

/**
 * An installed theme as it was last applied (`docs/THEMES.md`): its `family/variant` id and the
 * custom properties it sets over its base, which is {@link LayoutState.theme}. Cached here for the
 * same reason the theme itself is: so the next start paints it before `themes/list` answers.
 */
export interface AppliedInstalledTheme {
  id: string;
  properties: Record<string, string>;
}

/**
 * `apps/lilyforge`'s own opaque layout shape (*Data models*: "`LayoutState` is opaque to every
 * Rust crate except its own (de)serialisation at the `lilyproject::SessionState::layout`
 * boundary — the frontend owns its shape entirely"). Theme and locale live here too, per
 * the shell's analysis: persisted through the same opaque slot rather than
 * inventing a second configuration store.
 */
export interface LayoutState {
  /** The built-in theme on screen — or, with {@link installedTheme}, the one it is layered over. */
  theme: Theme;
  /** The installed theme on screen, if one is. Absent in every session written before themes
   * could be installed, which restores as "none". */
  installedTheme: AppliedInstalledTheme | undefined;
  locale: string;
  /** `dockview`'s own serialised layout (`IDockviewSerializedLayout`), or `null` before the
   * panel host has ever mounted. Never inspected by anything outside `shell/layout/`. */
  panels: unknown;
  /** Keybinding overrides, by command id — only entries
   * that diverge from the command's own `defaultKeybinding`. Persisted through this same opaque
   * session slot rather than a new mechanism. */
  keybindings: Record<string, string>;
  /** The Command Palette's own recent-usage history, most recently run first, command ids.
   * Same persistence reasoning as `keybindings`. */
  paletteRecent: string[];
  /** The preview's *Persistence* section: preview zoom/scroll state,
   * keyed per open entry point (the empty string `''` for "the project's default entry point" —
   * this module's panel does not yet offer its own entry-point picker, so every project session
   * has exactly one slot in practice today; the key exists so a future picker only needs to start
   * writing a second key, not a new persistence mechanism). Opaque here, exactly like `panels`
   * above: `apps/lilyforge/src/preview/previewStore.ts` owns the shape and does its own
   * defensive parsing of whatever this restores, the same "layout persists the bytes, the
   * consuming module interprets them" split `panels`/`PanelHost.tsx` already establish. */
  previewSessions: Record<string, unknown>;
  /** Which layout preset, if any, is
   * currently applied — `undefined` once the user's custom/default layout is restored. Additive,
   * optional, defensively parsed exactly like every other field here, so a session saved before
   * the design system (with no such field at all) restores as `undefined`, not an error. Presentation-only:
   * never itself the layout, only a label for whichever one `shell/workbench/presets.ts` last
   * applied. */
  lastWorkbenchPresetId: string | undefined;
  /** Whether the first-run route has been completed or dismissed. Persisted
   * through this same opaque session slot rather than a new mechanism, exactly like `keybindings`
   * above — and deliberately *not* a per-project fact: it records that this user has seen the
   * introduction, not that a particular project has. */
  onboardingSeen: boolean;
}

export const DEFAULT_LAYOUT_STATE: LayoutState = {
  theme: 'light',
  installedTheme: undefined,
  locale: 'en',
  panels: null,
  keybindings: {},
  paletteRecent: [],
  previewSessions: {},
  lastWorkbenchPresetId: undefined,
  onboardingSeen: false,
};

const PALETTE_RECENT_LIMIT = 10;

function isStringRecord(value: unknown): value is Record<string, string> {
  return (
    typeof value === 'object' &&
    value !== null &&
    Object.values(value as Record<string, unknown>).every((entry) => typeof entry === 'string')
  );
}

function isStringArray(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((entry) => typeof entry === 'string');
}

function isTheme(value: unknown): value is Theme {
  return value === 'light' || value === 'dark' || value === 'high-contrast';
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

/** The only shapes an installed theme's properties may take, checked again here because the session
 * file is on disk and editable: whatever is restored goes straight into the document's style. */
const THEME_PROPERTY = /^--(color-[a-z0-9-]+|shadow-color)$/;
const THEME_VALUE = /^#[0-9a-f]{6}([0-9a-f]{2})?$/;

function parseInstalledTheme(value: unknown): AppliedInstalledTheme | undefined {
  if (!isRecord(value) || typeof value.id !== 'string' || !isRecord(value.properties)) {
    return undefined;
  }
  const properties: Record<string, string> = {};
  for (const [property, colour] of Object.entries(value.properties)) {
    if (THEME_PROPERTY.test(property) && typeof colour === 'string' && THEME_VALUE.test(colour)) {
      properties[property] = colour;
    }
  }
  return { id: value.id, properties };
}

/** Parse a value that came back from `project/restore-session` into a {@link LayoutState},
 * falling back to the documented default for anything that is not the shape this app wrote
 * ("a corrupt or unreadable session state degrades to a fresh default layout, logged"). */
export function parseLayoutState(value: unknown): LayoutState {
  if (typeof value !== 'object' || value === null) {
    return DEFAULT_LAYOUT_STATE;
  }
  const record = value as Record<string, unknown>;
  return {
    theme: isTheme(record.theme) ? record.theme : DEFAULT_LAYOUT_STATE.theme,
    installedTheme: parseInstalledTheme(record.installedTheme),
    locale: typeof record.locale === 'string' ? record.locale : DEFAULT_LAYOUT_STATE.locale,
    panels: 'panels' in record ? record.panels : null,
    keybindings: isStringRecord(record.keybindings) ? record.keybindings : {},
    paletteRecent: isStringArray(record.paletteRecent) ? record.paletteRecent : [],
    previewSessions: isRecord(record.previewSessions) ? record.previewSessions : {},
    lastWorkbenchPresetId:
      typeof record.lastWorkbenchPresetId === 'string' ? record.lastWorkbenchPresetId : undefined,
    // Absent in every session written before the field existed, which restores as `false` — i.e. an
    // existing user sees the route once, which is the honest reading of "has not seen it yet".
    onboardingSeen: record.onboardingSeen === true,
  };
}

export interface LayoutStore {
  state: LayoutState;
  /** Whether the last restore fell back to the default because the persisted value was corrupt
   * or absent — the shell surfaces this once, per the design, rather than failing to launch. */
  restoredFromDefault: boolean;
  /** Whether `dockview`'s own `fromJSON` specifically rejected the persisted panel arrangement
   * (distinct from `restoredFromDefault`: this can be true even when a session was found and
   * every other field parsed, if only the panel geometry itself was malformed). */
  panelsCorrupt: boolean;
  /** `installed` layers an installed theme over `theme`; omitted, only the built-in one shows. */
  setTheme: (
    theme: Theme,
    client: BridgeClient | undefined,
    installed?: AppliedInstalledTheme,
  ) => void;
  setLocale: (locale: string, client: BridgeClient | undefined) => void;
  setPanels: (panels: unknown, client: BridgeClient | undefined) => void;
  /** `undefined` removes the override, reverting to the command's own `defaultKeybinding`. */
  setKeybinding: (commandId: string, binding: string | undefined, client: BridgeClient | undefined) => void;
  recordRecentCommand: (commandId: string, client: BridgeClient | undefined) => void;
  /** The preview's *Persistence* section, keyed **per build target** since
   * `targetKey` is a `lilyproject::target::BuildTargetId::key` —
   * `score.ly::draft`. See {@link LayoutState.previewSessions}'s own doc for the migration from
   * the single `''` slot every earlier session wrote. */
  setPreviewSession: (targetKey: string, session: unknown, client: BridgeClient | undefined) => void;
  setLastWorkbenchPreset: (presetId: string | undefined, client: BridgeClient | undefined) => void;
  /** Record that the first-run route has been completed or dismissed. */
  setOnboardingSeen: (seen: boolean, client: BridgeClient | undefined) => void;
  markPanelsCorrupt: () => void;
  hydrate: (persisted: unknown) => void;
}

function persist(state: LayoutState, client: BridgeClient | undefined): void {
  // Session state may not exist yet (no project has ever been restored) — the backend's
  // `project/save-session` handler already degrades that to a documented no-op (the
  // module documentation), so this store does not need to decide anything about it either.
  client?.request('project/save-session', { layout: state }).catch(() => {
    // A failed save is not fatal to the running session; the in-memory state above is already
    // correct, and the next successful save will catch up. Nothing more to decide here.
  });
}

export const useLayoutStore = create<LayoutStore>((set, get) => ({
  state: DEFAULT_LAYOUT_STATE,
  restoredFromDefault: true,
  panelsCorrupt: false,
  markPanelsCorrupt: () => {
    set({ panelsCorrupt: true });
  },
  setTheme: (theme, client, installed) => {
    const state = { ...get().state, theme, installedTheme: installed };
    set({ state });
    persist(state, client);
  },
  setLocale: (locale, client) => {
    const state = { ...get().state, locale };
    set({ state });
    persist(state, client);
  },
  setPanels: (panels, client) => {
    const state = { ...get().state, panels };
    set({ state });
    persist(state, client);
  },
  setKeybinding: (commandId, binding, client) => {
    let keybindings: Record<string, string>;
    if (binding === undefined) {
      const { [commandId]: _removed, ...rest } = get().state.keybindings;
      keybindings = rest;
    } else {
      keybindings = { ...get().state.keybindings, [commandId]: binding };
    }
    const state = { ...get().state, keybindings };
    set({ state });
    persist(state, client);
  },
  setPreviewSession: (targetKey, session, client) => {
    const previewSessions = { ...get().state.previewSessions, [targetKey]: session };
    const state = { ...get().state, previewSessions };
    set({ state });
    persist(state, client);
  },
  setLastWorkbenchPreset: (presetId, client) => {
    const state = { ...get().state, lastWorkbenchPresetId: presetId };
    set({ state });
    persist(state, client);
  },
  setOnboardingSeen: (onboardingSeen, client) => {
    const state = { ...get().state, onboardingSeen };
    set({ state });
    persist(state, client);
  },
  recordRecentCommand: (commandId, client) => {
    const paletteRecent = [
      commandId,
      ...get().state.paletteRecent.filter((id) => id !== commandId),
    ].slice(0, PALETTE_RECENT_LIMIT);
    const state = { ...get().state, paletteRecent };
    set({ state });
    persist(state, client);
  },
  hydrate: (persisted) => {
    if (persisted === null || persisted === undefined) {
      set({ state: DEFAULT_LAYOUT_STATE, restoredFromDefault: true });
      return;
    }
    set({ state: parseLayoutState(persisted), restoredFromDefault: false });
  },
}));
