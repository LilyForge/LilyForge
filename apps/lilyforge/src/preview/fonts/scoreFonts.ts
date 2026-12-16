// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Drawing a score's text in the fonts it was engraved with.
 *
 * LilyPond's SVG output names its text fonts and carries none of them. LilyPond's own, C059 and
 * Nimbus among them, are not installed fonts, so left to itself the webview draws substitutes.
 * Since every word is placed by its engraved width, a substitute also runs words together or pulls
 * them apart.
 *
 * So the page asks the bridge for the files (`preview/fonts`), loads them under private family
 * names, and points the SVG's `font-family` attributes at those names — in the inlined markup
 * only; the build's files are never changed. The bridge answers nothing for an installed font,
 * which the webview draws by the name that stays in the list.
 */

import type { previewFonts, previewFontsResult } from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../../bridge/client.js';
import { log } from '../../log.js';

/** The `font-family` attribute of a `<text>` or `<tspan>`: LilyPond always quotes it with `"`. */
const FONT_FAMILY = /(<(?:text|tspan)\b[^>]*?\sfont-family=")([^"]*)(")/g;

/** The generic names a score may carry, as CSS spells them: `sans` alone means nothing to CSS. */
const GENERIC_FALLBACK: Readonly<Record<string, string>> = {
  serif: 'serif',
  sans: 'sans-serif',
  'sans-serif': 'sans-serif',
  monospace: 'monospace',
};

/** One loaded (or loading) family per `font-family` value, for the session: the private name its
 * faces are registered under, or `null` when the bridge found none. */
const families = new Map<string, Promise<string | null>>();
let nextFamily = 0;

export function clearScoreFontCache(): void {
  families.clear();
}

function decodeAttribute(value: string): string {
  return value
    .replaceAll('&quot;', '"')
    .replaceAll('&apos;', "'")
    .replaceAll('&lt;', '<')
    .replaceAll('&gt;', '>')
    .replaceAll('&amp;', '&');
}

function base64ToBytes(base64: string): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
}

async function register(
  alias: string,
  faces: previewFontsResult.PreviewFontFaceDto[],
): Promise<string | null> {
  const loaded = await Promise.allSettled(
    faces.map(async (face) => {
      const font = new FontFace(alias, base64ToBytes(face['bytes-base64']), {
        weight: String(face.weight),
        style: face.italic ? 'italic' : 'normal',
      });
      document.fonts.add(await font.load());
    }),
  );
  return loaded.some((result) => result.status === 'fulfilled') ? alias : null;
}

/** Ask for every family not asked for yet, in one request. */
function request(names: readonly string[], client: BridgeClient): void {
  const missing = names.filter((name) => !families.has(name));
  if (missing.length === 0) {
    return;
  }
  const answer = client.request<
    previewFonts.PreviewFontsParamsDto,
    previewFontsResult.PreviewFontsDto
  >('preview/fonts', { families: missing });
  for (const name of missing) {
    nextFamily += 1;
    const alias = `lf-score-${String(nextFamily)}`;
    const family = answer.then((result) =>
      register(
        alias,
        result.faces.filter((face) => face.family === name),
      ),
    );
    families.set(name, family);
    // A failed request is asked again by the next page that needs the family.
    family.catch((error: unknown) => {
      log.warn('score-fonts', `could not load the font ${name}`, error);
      if (families.get(name) === family) {
        families.delete(name);
      }
    });
  }
}

/** The CSS family list for one attribute value: the loaded fonts first, then the names as written. */
function familyList(name: string, alias: string | null): string {
  const written = name
    .split(',')
    .map((part) => part.trim().replace(/["'\\<>&]/g, ''))
    .filter((part) => part !== '')
    .map((part) => GENERIC_FALLBACK[part] ?? `'${part}'`);
  return [...(alias === null ? [] : [alias]), ...written].join(', ');
}

/**
 * `svg` with its text pointed at the fonts it names, once those are loaded. Never rejects: a page
 * whose fonts cannot be had is still the page, drawn with the webview's substitutes.
 */
export async function withScoreFonts(
  svg: string,
  client: BridgeClient | undefined,
): Promise<string> {
  if (!client || typeof FontFace === 'undefined') {
    return svg;
  }
  const names = [...new Set(Array.from(svg.matchAll(FONT_FAMILY), (match) => match[2] ?? ''))];
  if (names.length === 0) {
    return svg;
  }
  const decoded = new Map(names.map((value) => [value, decodeAttribute(value)]));
  request([...decoded.values()], client);
  const lists = new Map<string, string>();
  await Promise.all(
    [...decoded].map(async ([value, name]) => {
      const alias = await families.get(name)?.catch(() => null);
      lists.set(value, familyList(name, alias ?? null));
    }),
  );
  return svg.replace(
    FONT_FAMILY,
    (_match, before: string, value: string, after: string) =>
      `${before}${lists.get(value) ?? value}${after}`,
  );
}
