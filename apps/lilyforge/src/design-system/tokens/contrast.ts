// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * WCAG 2.1 contrast-ratio arithmetic, used only by tests — `contrast.test.ts`, and
 * `../themes/themeBuilder.test.ts` to hold the theme builder's own copy to it (themes are
 * "each verified against WCAG contrast requirements as a real, automated check"). Pure colour maths —
 * no rendering, no DOM — so the same function that computes a ratio here is what the test asserts
 * a threshold against, with nothing in between to get out of sync.
 */

/** A colour as 8-bit sRGB channels. */
export interface Rgb {
  r: number;
  g: number;
  b: number;
}

/** Parse a `#rrggbb` or `#rgb` hex colour. Throws on anything else — every token this module
 * checks is authored as hex, and a silently-ignored malformed token would defeat the check. */
export function parseHex(hex: string): Rgb {
  const normalised = hex.trim().replace(/^#/, '');
  const expanded =
    normalised.length === 3
      ? normalised
          .split('')
          .map((char) => char + char)
          .join('')
      : normalised;
  if (!/^[0-9a-fA-F]{6}$/.test(expanded)) {
    throw new Error(`not a hex colour: ${hex}`);
  }
  return {
    r: parseInt(expanded.slice(0, 2), 16),
    g: parseInt(expanded.slice(2, 4), 16),
    b: parseInt(expanded.slice(4, 6), 16),
  };
}

function linearise(channel: number): number {
  const c = channel / 255;
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

/** Relative luminance per the WCAG 2.1 definition. */
export function relativeLuminance(colour: Rgb): number {
  return (
    0.2126 * linearise(colour.r) + 0.7152 * linearise(colour.g) + 0.0722 * linearise(colour.b)
  );
}

/** The WCAG 2.1 contrast ratio between two colours, always >= 1. */
export function contrastRatio(a: Rgb, b: Rgb): number {
  const lighter = Math.max(relativeLuminance(a), relativeLuminance(b));
  const darker = Math.min(relativeLuminance(a), relativeLuminance(b));
  return (lighter + 0.05) / (darker + 0.05);
}

/** WCAG 2.1 AA thresholds (§1.4.3). "Large text" is >= 18pt, or >= 14pt bold. */
export const WCAG_AA_NORMAL_TEXT = 4.5;
export const WCAG_AA_LARGE_TEXT = 3.0;
