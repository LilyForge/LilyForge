// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  DEFAULT_EDITOR_SETTINGS,
  editorOptionsFor,
  editorSettingsFrom,
  fontStack,
  lineHeightFor,
  modelOptionsFor,
} from './editorSettings.js';

describe('editorSettings', () => {
  it('reads every editor setting, defaulting what is missing or mistyped', () => {
    expect(editorSettingsFrom(null)).toEqual(DEFAULT_EDITOR_SETTINGS);
    expect(
      editorSettingsFrom({
        editor: {
          'font-size': 16,
          'font-family': 'JetBrains Mono',
          'font-ligatures': true,
          'tab-size': 4,
          'word-wrap': 'on',
          minimap: true,
          'render-whitespace': 'yes',
          'inlay-hints': 'while-pressed',
        },
      }),
    ).toEqual({
      fontSize: 16,
      fontFamily: 'JetBrains Mono',
      fontLigatures: true,
      tabSize: 4,
      wordWrap: true,
      minimap: true,
      renderWhitespace: false,
      inlayHints: 'while-pressed',
    });
    expect(editorSettingsFrom({ editor: { 'font-family': '  ' } }).fontFamily).toBeNull();
    expect(editorSettingsFrom({ editor: { 'inlay-hints': 'sometimes' } }).inlayHints).toBe('on');
  });

  it('puts the chosen family in front of the base stack, quoted', () => {
    expect(fontStack(null, 'ui-monospace, monospace')).toBe('ui-monospace, monospace');
    expect(fontStack('Fira Code', 'monospace')).toBe('"Fira Code", monospace');
    expect(fontStack('a"b\\c', 'monospace')).toBe('"a\\"b\\\\c", monospace');
  });

  it('turns settings into Monaco options on the chrome rhythm', () => {
    expect(lineHeightFor(13)).toBe(20);
    expect(lineHeightFor(18)).toBe(28);
    const options = editorOptionsFor(
      { ...DEFAULT_EDITOR_SETTINGS, fontSize: 18, fontFamily: 'Menlo', wordWrap: true, renderWhitespace: true },
      'monospace',
    );
    expect(options).toMatchObject({
      fontSize: 18,
      lineHeight: 28,
      fontFamily: '"Menlo", monospace',
      wordWrap: 'on',
      minimap: { enabled: false },
      renderWhitespace: 'all',
      fontLigatures: false,
      inlayHints: { enabled: 'on' },
    });
    expect(editorOptionsFor({ ...DEFAULT_EDITOR_SETTINGS, inlayHints: 'while-pressed' }, 'monospace').inlayHints).toEqual({
      enabled: 'offUnlessPressed',
    });
    expect(editorOptionsFor({ ...DEFAULT_EDITOR_SETTINGS, inlayHints: 'off' }, 'monospace').inlayHints).toEqual({
      enabled: 'off',
    });
    expect(modelOptionsFor({ ...DEFAULT_EDITOR_SETTINGS, tabSize: 4 })).toEqual({
      tabSize: 4,
      indentSize: 4,
      insertSpaces: true,
    });
  });
});
