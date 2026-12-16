// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Maps the design system's three themes onto Monaco's own theming API
 * ("Monaco's own theming API, not a fourth,
 * editor-specific theme system"). Monaco bakes colours into a theme at `defineTheme` time — a
 * live CSS custom property is not enough on its own — so this reads the *currently applied*
 * values of `../../design-system/tokens/tokens.css`/`../../design-system/themes/*.css`'s custom
 * properties each time the theme changes, rather than hand-maintaining a second, parallel
 * palette that could drift from the CSS.
 */

import * as monaco from 'monaco-editor/editor/editor.api';
import type { Theme } from '../../stores/layoutStore.js';

const MONACO_THEME_NAME = 'lilyforge';

/** Monaco's own token-colour parser (`monaco-editor/esm/vs/editor/common/languages/supports/
 * tokenization.js`'s `ColorMap`) accepts only an optional `#` followed by exactly 6 or 8 hex
 * digits — a 3-digit shorthand like `#fff` fails its regex and `defineTheme` throws
 * ("Illegal value for token color: #fff"), taking the whole editor down with it (caught by
 * `design-system/primitives/ErrorBoundary.js`, but still a real, user-visible crash). WebKit's
 * `getComputedStyle().getPropertyValue()` serialises a custom property whose *declared* value is
 * a shortenable 6-digit hex (`--color-text-primary: #ffffff` in `themes/high-contrast.css`, the
 * only theme built almost entirely from pure black/white) back out in 3-digit shorthand — found
 * live, switching to the high-contrast theme, while validating on a real desktop.
 * Chromium/Vite's dev-server preview never hits this: it serialises
 * computed custom properties as written, never shortened. */
export function expandShorthandHex(value: string): string {
  const match = /^#([0-9a-fA-F])([0-9a-fA-F])([0-9a-fA-F])$/.exec(value);
  const r = match?.[1];
  const g = match?.[2];
  const b = match?.[3];
  if (!r || !g || !b) {
    return value;
  }
  return `#${r}${r}${g}${g}${b}${b}`;
}

function token(name: string): string {
  const value = getComputedStyle(document.documentElement).getPropertyValue(`--${name}`).trim();
  // A custom property Monaco cannot use (missing, or a non-colour value like a `rgb(0 0 0 /
  // 0.16)` shadow) falls back to a colour Monaco always accepts — better than `defineTheme`
  // throwing and leaving the editor on its own built-in theme with no explanation.
  return value === '' ? '#000000' : expandShorthandHex(value);
}

function baseTheme(theme: Theme): monaco.editor.BuiltinTheme {
  switch (theme) {
    case 'dark':
      return 'vs-dark';
    case 'high-contrast':
      return 'hc-black';
    case 'light':
      return 'vs';
  }
}

/** Monaco accepts `#RRGGBBAA`, so a translucent colour is expressible without a second token per
 * opacity level: this appends an alpha byte to a token's own six-digit value. Used for the
 * overlays Monaco paints *behind* text — selection, current-line, match highlights — where an
 * opaque fill would either hide the text or have to be hand-tuned per theme to avoid it. The old
 * theme handed `editor.selectionBackground` the opaque accent, which is why selected code went
 * unreadable the moment it was selected. */
function alpha(name: string, hex: string): string {
  return `${token(name)}${hex}`;
}

/**
 * One rule per semantic token type `lilyls` advertises (`crates/lilyls/src/semtok.rs`'s legend),
 * from the same six-colour syntax palette as the fallback grammar — so a file does not change
 * colour scheme the moment the server's tokens replace the grammar's. Monaco styles a semantic
 * token by matching `type.modifier…` against these rules by prefix; a type with *no* rule is not
 * left alone but painted in the editor's default foreground over whatever the grammar had, which
 * is why every type needs one (`theme.test.ts` checks the list against the legend).
 *
 * Scheme is told apart by role: its special forms take the keyword colour, numbers and literals
 * the number colour, quote marks and the `#`/`$` that enters it the keyword colour, and its
 * parentheses the punctuation colour. The `embeddedScheme` modifier on every Scheme token needs
 * no rule of its own: `keyword.embeddedScheme` falls back to `keyword`.
 */
export function semanticTokenRules(): monaco.editor.ITokenThemeRule[] {
  return [
    { token: 'comment', foreground: token('color-syntax-comment'), fontStyle: 'italic' },
    { token: 'string', foreground: token('color-syntax-string') },
    // A LilyPond command, `\relative`: what the fallback grammar colours as a keyword.
    { token: 'function', foreground: token('color-syntax-keyword') },
    { token: 'number', foreground: token('color-syntax-number') },
    { token: 'variable', foreground: token('color-syntax-variable') },
    { token: 'pitch', foreground: token('color-syntax-variable') },
    { token: 'keyword', foreground: token('color-syntax-keyword') },
    { token: 'operator', foreground: token('color-syntax-keyword') },
    { token: 'punctuation', foreground: token('color-syntax-punctuation') },
    { token: 'constant', foreground: token('color-syntax-number') },
  ];
}

function themeData(theme: Theme): monaco.editor.IStandaloneThemeData {
  return {
    base: baseTheme(theme),
    inherit: true,
    // The fallback Monarch grammar's own token scopes (`./language/lilypond.monarch.js`) — every
    // scope it emits, coloured from the design system's dedicated syntax palette
    // (`--color-syntax-*`). Deliberately *not* the semantic UI tokens it used to read
    // (`--color-success` for strings, `--color-warning` for numbers): those carry status meaning,
    // so borrowing them tinted every score with the diagnostics vocabulary — a green string reads
    // as "this is fine" rather than as a string.
    rules: [
      { token: 'comment.lilypond', foreground: token('color-syntax-comment'), fontStyle: 'italic' },
      { token: 'string.lilypond', foreground: token('color-syntax-string') },
      { token: 'number.lilypond', foreground: token('color-syntax-number') },
      { token: 'keyword.lilypond', foreground: token('color-syntax-keyword') },
      { token: 'variable.lilypond', foreground: token('color-syntax-variable') },
      { token: 'delimiter.lilypond', foreground: token('color-syntax-punctuation') },
      ...semanticTokenRules(),
    ],
    colors: {
      // The editor is *content*, and takes the content surface — the same one the active tab above
      // it takes, so the two read as one region. This previously read `--color-surface-app`, the
      // window-chrome surface, which since the surface ramp was reordered left the editor painted
      // a step *lighter* than the panel containing it: the brightest rectangle in the window was
      // the one the eye rests on longest.
      'editor.background': token('color-surface-content'),
      'editor.foreground': token('color-syntax-variable'),
      'editorGutter.background': token('color-surface-content'),
      'editorStickyScroll.background': token('color-surface-content'),
      'editorStickyScrollHover.background': token('color-surface-panel'),

      // The gutter recedes: line numbers are reference material, read on demand, and at full
      // strength they compete column-for-column with the code itself.
      'editorLineNumber.foreground': token('color-text-disabled'),
      'editorLineNumber.activeForeground': token('color-text-secondary'),
      'editorCursor.foreground': token('color-accent'),
      'editorWhitespace.foreground': token('color-border'),
      'editorIndentGuide.background1': token('color-border-variant'),
      'editorIndentGuide.activeBackground1': token('color-border'),

      // Every overlay Monaco paints behind text is translucent, so the text stays the thing being
      // read. The current line is the quietest of them; a selection is the loudest.
      'editor.lineHighlightBackground': alpha('color-text-primary', '0a'),
      'editor.lineHighlightBorder': '#00000000',
      'editor.selectionBackground': alpha('color-accent', '40'),
      'editor.inactiveSelectionBackground': alpha('color-accent', '22'),
      'editor.selectionHighlightBackground': alpha('color-accent', '22'),
      'editor.wordHighlightBackground': alpha('color-accent', '1f'),
      'editor.wordHighlightStrongBackground': alpha('color-accent', '2e'),
      'editor.findMatchBackground': alpha('color-warning', '55'),
      'editor.findMatchHighlightBackground': alpha('color-warning', '33'),
      'editorBracketMatch.background': alpha('color-accent', '26'),
      'editorBracketMatch.border': token('color-accent'),

      // Floating surfaces (hover cards, the suggestion list) are the design system's raised
      // surface with its own border and its own selected-row treatment — otherwise Monaco falls
      // back to its built-in theme for them and the app grows a second, unrelated popover style.
      'editorWidget.background': token('color-surface-raised'),
      'editorWidget.border': token('color-border'),
      'editorSuggestWidget.background': token('color-surface-raised'),
      'editorSuggestWidget.border': token('color-border'),
      'editorSuggestWidget.selectedBackground': alpha('color-accent', '33'),
      'editorSuggestWidget.highlightForeground': token('color-accent'),
      // The selected row's own foregrounds. The base theme's assume a solid dark selection (white
      // text in `vs`), which vanishes on the translucent tint above. The matched letters take the
      // hover accent: the plain one falls just short of 4.5:1 on that tint in the light theme.
      'editorSuggestWidget.selectedForeground': token('color-text-primary'),
      'editorSuggestWidget.selectedIconForeground': token('color-text-primary'),
      'editorSuggestWidget.focusHighlightForeground': token('color-accent-hover'),
      'editorHoverWidget.foreground': token('color-text-primary'),
      'textLink.foreground': token('color-accent'),
      'textLink.activeForeground': token('color-accent-hover'),
      'editorHoverWidget.background': token('color-surface-raised'),
      'editorHoverWidget.border': token('color-border'),

      'editorError.foreground': token('color-danger'),
      'editorWarning.foreground': token('color-warning'),
      'editorInfo.foreground': token('color-accent'),

      // The scrollbar matches the one every other scrollable region in the app now draws
      // (`design-system/tokens/tokens.css`): a thumb, no track, no shadow.
      'scrollbar.shadow': '#00000000',
      'scrollbarSlider.background': alpha('color-text-primary', '1f'),
      'scrollbarSlider.hoverBackground': alpha('color-text-primary', '33'),
      'scrollbarSlider.activeBackground': alpha('color-text-primary', '4d'),
      'editorOverviewRuler.border': '#00000000',
      'editorOverviewRuler.background': token('color-surface-content'),
    },
  };
}

/**
 * (Re)define and activate Monaco's theme from the design system's currently applied custom
 * properties. Call whenever the app's own theme changes — see `useSyncMonacoTheme` below, which
 * also guarantees `data-theme` is set before this reads it, regardless of effect ordering against
 * `ThemeProvider`'s own.
 */
export function syncMonacoTheme(theme: Theme): void {
  monaco.editor.defineTheme(MONACO_THEME_NAME, themeData(theme));
  monaco.editor.setTheme(MONACO_THEME_NAME);
}
