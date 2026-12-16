// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The URL a documentation page is framed at.
 *
 * # Why the origin is derived rather than configured
 *
 * Tauri v2 gives a custom scheme a different origin per platform: `lilyforge-docs://localhost` on
 * macOS, Linux and iOS, and `http://lilyforge-docs.localhost` on Windows and Android. The frontend
 * has no need to be *told* which it is — the shell itself is served under the matching pair
 * (`tauri://localhost` against `http://tauri.localhost`), so the answer is already in
 * `window.location.protocol`. Deriving it removes a setting that could disagree with reality, and
 * a platform check that would have to be kept in step with Tauri's own mapping.
 *
 * Qualification confirmed both spellings load: WebKitGTK 605.1.15 framed the first
 * and WebView2 (msedge 152) the second.
 */

/** The scheme's own name, as registered in `apps/lilyforge/src-tauri/src/main.rs`. */
const SCHEME = 'lilyforge-docs';

/** The directory the manuals sit in, within an HTML documentation root. */
const MANUALS = 'Documentation';

/** Where the scheme serves LilyForge's own manual, which is embedded rather than found on disk —
 * `lilytool::docs::manual::SERVED_DIRECTORY`. */
const LILYFORGE_MANUAL = 'LilyForge';

/** Which body of documentation a page belongs to, as the bridge labels every hit. */
export type DocsCorpus = 'lilypond' | 'lilyforge';

/**
 * The origin `SCHEME` has in this webview.
 *
 * `protocol` is `http:` exactly where Tauri maps custom schemes onto `http://<scheme>.localhost`,
 * which is the same condition that decides the documentation scheme's own spelling.
 */
export function documentationOrigin(location: Pick<Location, 'protocol'> = window.location): string {
  return location.protocol === 'http:'
    ? `http://${SCHEME}.localhost`
    : `${SCHEME}://localhost`;
}

/**
 * The absolute URL for `page` — relative to the manuals directory for a LilyPond page, or to
 * LilyForge's manual for one of its pages, as `DocsHitDto.page` is — and an optional anchor.
 *
 * The anchor is appended verbatim: it comes from the index, which took it from the manual's own
 * `id` attribute, and re-encoding it here would produce a fragment the page does not contain.
 */
export function documentationUrl(
  page: string,
  anchor?: string | null,
  location?: Pick<Location, 'protocol'>,
  corpus: DocsCorpus = 'lilypond',
): string {
  const directory = corpus === 'lilyforge' ? LILYFORGE_MANUAL : MANUALS;
  const base = `${documentationOrigin(location)}/${directory}/${page}`;
  return anchor ? `${base}#${anchor}` : base;
}
