// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Every foreground/background pairing this design system renders, and the WCAG threshold each must
 * clear. Checked against the built-in themes by `contrast.test.ts`, and handed to the theme builder
 * (`docs/book/src/theme-builder/`) so an installed theme is held to the same pairs.
 */

import { WCAG_AA_LARGE_TEXT, WCAG_AA_NORMAL_TEXT } from './contrast.js';

/** One pair this design system actually renders: a foreground token over a background token, and
 * the WCAG threshold that pairing must clear (text vs. a merely-decorative UI element). */
export interface Pair {
  readonly foreground: string;
  readonly background: string;
  readonly threshold: number;
}

export const TEXT_PAIRS: Pair[] = [
  { foreground: 'color-text-primary', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-primary', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-primary', background: 'color-surface-raised', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-primary', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-secondary', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-secondary', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-secondary', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  // `--color-text-tertiary` is the quietest tone this design system will render *as text* (the
  // `.lf-label-micro` section headers and table column heads); everything quieter than it is
  // `--color-text-disabled`, which WCAG exempts. It therefore has to clear AA on all three of the
  // surfaces a panel can put it on, not merely look subordinate on one of them.
  { foreground: 'color-text-tertiary', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-tertiary', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-tertiary', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-text-on-accent', background: 'color-accent', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-danger-text', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-danger-text', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-warning-text', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-warning-text', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-accent', background: 'color-surface-app', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-accent', background: 'color-surface-panel', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-accent', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  // The editor's syntax palette. Source code *is* body text — the longest-read text in the whole
  // application — so every scope is held to the same AA threshold as chrome text, against the
  // surface the editor actually paints (`editor/monaco/theme.ts` maps `editor.background` to
  // `--color-surface-content`). A "dimmed" comment colour is the one that fails this in practice,
  // and it is also the one a reader most often has to go back and read.
  { foreground: 'color-syntax-comment', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-syntax-string', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-syntax-number', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-syntax-keyword', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-syntax-variable', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-syntax-punctuation', background: 'color-surface-content', threshold: WCAG_AA_NORMAL_TEXT },
  // The design system's `StatusChip`/evidence vocabulary: every tone's text token against its own tinted
  // surface token, the exact pairing `StatusChip.css` renders.
  { foreground: 'color-success-text', background: 'color-success-surface', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-warning-text', background: 'color-warning-surface', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-danger-text', background: 'color-danger-surface', threshold: WCAG_AA_NORMAL_TEXT },
  { foreground: 'color-accent', background: 'color-accent-surface', threshold: WCAG_AA_NORMAL_TEXT },
  {
    foreground: 'color-evidence-inferred-text',
    background: 'color-evidence-inferred-surface',
    threshold: WCAG_AA_NORMAL_TEXT,
  },
  {
    foreground: 'color-evidence-unresolved-text',
    background: 'color-evidence-unresolved-surface',
    threshold: WCAG_AA_NORMAL_TEXT,
  },
  {
    foreground: 'color-evidence-proposed-text',
    background: 'color-evidence-proposed-surface',
    threshold: WCAG_AA_NORMAL_TEXT,
  },
];

/** Non-text UI elements (borders, focus rings): WCAG 2.1 §1.4.11, 3:1 against the surface they
 * sit on. */
export const UI_PAIRS: Pair[] = [
  { foreground: 'color-border-strong', background: 'color-surface-panel', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-border-strong', background: 'color-surface-app', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-focus-ring', background: 'color-surface-panel', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-focus-ring', background: 'color-surface-content', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-success', background: 'color-surface-panel', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-danger', background: 'color-surface-panel', threshold: WCAG_AA_LARGE_TEXT },
  { foreground: 'color-warning', background: 'color-surface-panel', threshold: WCAG_AA_LARGE_TEXT },
];
