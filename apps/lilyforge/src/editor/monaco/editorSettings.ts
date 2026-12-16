// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The `editor.*` settings, as the editor applies them.
 *
 * # What this fixes
 *
 * The backend has always classified `editor.font-size`, `editor.tab-size`, `editor.word-wrap`,
 * `editor.minimap` and `editor.render-whitespace` as taking effect *immediately*, and the Settings
 * dialog wrote them — but nothing read them: `Editor.tsx` created every instance with fixed values.
 * A user changed a setting, saw its origin change, and saw nothing else happen. This module turns
 * the resolved settings into Monaco's options, and `Editor.tsx` applies them to every instance and
 * every model whenever they change.
 *
 * # The font
 *
 * `editor.font-family` names one installed family. The editor puts it in front of the design
 * system's own monospaced stack, so a family that is not installed — a settings file copied from
 * another machine — degrades to the ordinary editor font rather than to the browser's default
 * serif. Monaco measures character widths itself, outside the page's cascade, so a changed font is
 * followed by `remeasureFonts` once the face has loaded; without it the cursor and selections
 * drift from the text they belong to.
 */

import { useShallow } from 'zustand/react/shallow';

import { useSettingsStore } from '../../stores/settingsStore.js';

/** When inlay hints are drawn: always, never, or only while Ctrl+Alt (Ctrl+Option) is held. */
export type InlayHintsMode = 'on' | 'off' | 'while-pressed';

const INLAY_HINTS_MODES: readonly InlayHintsMode[] = ['on', 'off', 'while-pressed'];

export interface EditorSettings {
  fontSize: number;
  /** One family name, or `null` for the design system's monospaced stack. */
  fontFamily: string | null;
  fontLigatures: boolean;
  tabSize: number;
  wordWrap: boolean;
  minimap: boolean;
  renderWhitespace: boolean;
  inlayHints: InlayHintsMode;
}

/** The backend's defaults (`lilybridge::config::EditorConfig::default`), used until settings load. */
export const DEFAULT_EDITOR_SETTINGS: EditorSettings = {
  fontSize: 13,
  fontFamily: null,
  fontLigatures: false,
  tabSize: 2,
  wordWrap: false,
  minimap: false,
  renderWhitespace: false,
  inlayHints: 'on',
};

/** The editor settings in a resolved settings value, each missing or ill-typed field at its default. */
export function editorSettingsFrom(value: unknown): EditorSettings {
  const editor = (value as { editor?: Record<string, unknown> } | null | undefined)?.editor ?? {};
  const number = (key: string, fallback: number) => {
    const candidate = editor[key];
    return typeof candidate === 'number' && Number.isFinite(candidate) ? candidate : fallback;
  };
  const boolean = (key: string, fallback: boolean) => {
    const candidate = editor[key];
    return typeof candidate === 'boolean' ? candidate : fallback;
  };
  const family = editor['font-family'];
  const inlayHints = editor['inlay-hints'];
  return {
    fontSize: number('font-size', DEFAULT_EDITOR_SETTINGS.fontSize),
    fontFamily: typeof family === 'string' && family.trim() !== '' ? family : null,
    fontLigatures: boolean('font-ligatures', DEFAULT_EDITOR_SETTINGS.fontLigatures),
    tabSize: number('tab-size', DEFAULT_EDITOR_SETTINGS.tabSize),
    wordWrap: editor['word-wrap'] === 'on',
    minimap: boolean('minimap', DEFAULT_EDITOR_SETTINGS.minimap),
    renderWhitespace: boolean('render-whitespace', DEFAULT_EDITOR_SETTINGS.renderWhitespace),
    inlayHints: INLAY_HINTS_MODES.includes(inlayHints as InlayHintsMode)
      ? (inlayHints as InlayHintsMode)
      : DEFAULT_EDITOR_SETTINGS.inlayHints,
  };
}

/**
 * `family` in front of `base`, quoted as CSS requires. The backend refuses quotes, backslashes and
 * commas in a family name; they are escaped here as well, so a value that reached the frontend by
 * another route still cannot break out of its quotes.
 */
export function fontStack(family: string | null, base: string): string {
  if (family === null) {
    return base;
  }
  const escaped = family.replace(/[\\"]/g, (character) => `\\${character}`);
  return `"${escaped}", ${base}`;
}

/** The line height for a font size: the chrome's own 13/20 rhythm, at any size. */
export function lineHeightFor(fontSize: number): number {
  return Math.round((fontSize * 20) / 13);
}

const INLAY_HINTS_ENABLED = {
  on: 'on',
  off: 'off',
  'while-pressed': 'offUnlessPressed',
} as const satisfies Record<InlayHintsMode, string>;

/** The Monaco editor options these settings decide. */
export function editorOptionsFor(settings: EditorSettings, baseFontStack: string) {
  return {
    fontSize: settings.fontSize,
    lineHeight: lineHeightFor(settings.fontSize),
    fontFamily: fontStack(settings.fontFamily, baseFontStack),
    fontLigatures: settings.fontLigatures,
    wordWrap: settings.wordWrap ? ('on' as const) : ('off' as const),
    minimap: { enabled: settings.minimap },
    // `selection` rather than `none` when off: whitespace inside a selection is still drawn, which
    // is what makes a selected run of spaces distinguishable from a tab.
    renderWhitespace: settings.renderWhitespace ? ('all' as const) : ('selection' as const),
    // Monaco's own press-to-show mode: hidden until Ctrl+Alt (Ctrl+Option on a Mac) is held, and
    // taking no room in the line meanwhile.
    inlayHints: { enabled: INLAY_HINTS_ENABLED[settings.inlayHints] },
  };
}

/** The Monaco model options these settings decide. LilyPond is indented with spaces. */
export function modelOptionsFor(settings: EditorSettings) {
  return { tabSize: settings.tabSize, indentSize: settings.tabSize, insertSpaces: true };
}

/** The current editor settings, re-rendering only when one of them changes. */
export function useEditorSettings(): EditorSettings {
  return useSettingsStore(
    useShallow((store) => (store.settings ? editorSettingsFrom(store.settings.value) : DEFAULT_EDITOR_SETTINGS)),
  );
}
