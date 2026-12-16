// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Fetching one build artifact's bytes (the preview's analysis, "Binary
 * payloads, concretely"). Two paths exist, deliberately:
 *
 * - {@link fetchArtifactViaProtocol}: the hot path a real preview page uses by default — a same-
 *   origin-scheme `fetch()` against `lilyforge-artifact://{handle}`, resolved entirely inside the
 *   webview by the custom URI-scheme protocol handler `apps/lilyforge/src-tauri/src/main.rs`
 *   registers. Raw bytes, no JSON envelope, no base64.
 * - {@link fetchArtifactViaDispatcher}: `build/fetch-artifact` over the ordinary bridge dispatcher
 *   (base64-in-JSON) — kept available for completeness and testability over every transport
 *   (`crates/lilybridge/src/dto/build.rs::ArtifactBytesDto`'s own doc), and as this module's
 *   fallback when the custom protocol is unavailable (a non-Tauri host, or the protocol simply
 *   not being registered in whatever environment this code is running in).
 *
 * # Why this file's `fetch()` call does not violate "no direct invoke() outside src/bridge/"
 *
 * `docs/CONVENTIONS.md` §2 forbids calling into Tauri's IPC layer from outside `src/bridge/`, and
 * `eslint.config.js` mechanises that by banning `@tauri-apps/api/core`'s `invoke()` everywhere
 * else. The call below is not that: it never imports `@tauri-apps/api`, never calls `invoke()`,
 * and does not go through `BridgeClient` at all. It is a same-origin-scheme `fetch()` the webview
 * itself resolves via a protocol handler Tauri registers at the `Builder` level — architecturally
 * closer to an `<img src="app-asset://…">` load than to an IPC round trip. `eslint.config.js`'s
 * general `no-restricted-globals` ban on `fetch` (`docs/NON-GOALS.md` §7, "no network requests at
 * runtime") is narrowed for this one file precisely because this is not a network request either:
 * it never leaves the process. See that file's own comment beside the exception.
 */

import type { BridgeClient } from '../../bridge/client.js';
import type { buildArtifactBytes, buildFetchArtifact } from '@lilyforge/lilybridge-client';

/** One artifact's bytes, already decoded to text — every artifact this module fetches for the
 * preview is SVG, which is UTF-8 text, so nothing downstream of this module ever handles a raw
 * byte buffer. */
export interface FetchedArtifact {
  contentType: string;
  text: string;
}

const CUSTOM_PROTOCOL_SCHEME = 'lilyforge-artifact';
const CUSTOM_PROTOCOL_ORIGIN = `${CUSTOM_PROTOCOL_SCHEME}://localhost`;

/** Tauri's own injected URL mapper. Not an import of `@tauri-apps/api`, and not IPC: this is the
 * exact object that package's `convertFileSrc()` delegates to, and the function itself is pure
 * string work with no round trip. */
interface TauriInternals {
  convertFileSrc?: (path: string, protocol?: string) => string;
}

/**
 * The URL a custom-scheme artifact request must actually be addressed to **on this platform**.
 *
 * A custom scheme does not have one origin across platforms: Tauri v2 serves it as
 * `lilyforge-artifact://localhost/{handle}` on macOS/Linux/iOS but as
 * `http://lilyforge-artifact.localhost/{handle}` on Windows/Android (`main.rs`'s protocol handler
 * documents both). Hardcoding the first form meant the `fetch()` below could never resolve on
 * Windows — and because {@link fetchArtifactText} falls back to the bridge dispatcher on *any*
 * protocol failure, nothing surfaced: previews still rendered, having silently paid base64-in-JSON
 * for every page instead of the zero-copy path this protocol exists to provide. Found by desktop testing's
 * Windows qualification; the CSP in `tauri.conf.json`
 * already allowed the Windows origin, so only this construction was ever wrong.
 *
 * `window.__TAURI_INTERNALS__.convertFileSrc` is preferred over re-deriving the rule here because
 * Tauri templates that function with the *real* `osName` and protocol scheme at build time
 * (`tauri-2.11.5/scripts/core.js`), so it cannot drift from what the Rust side actually registered
 * the way a copy of the rule in this file could. It already applies `encodeURIComponent` itself.
 * The literal fallback keeps a non-Tauri host (Vitest, a browser dev server) on the previous
 * behaviour: an unresolvable URL whose failure routes to the dispatcher, exactly as before.
 */
function artifactProtocolUrl(handle: string): string {
  const internals = (window as { __TAURI_INTERNALS__?: TauriInternals }).__TAURI_INTERNALS__;
  if (typeof internals?.convertFileSrc === 'function') {
    return internals.convertFileSrc(handle, CUSTOM_PROTOCOL_SCHEME);
  }
  return `${CUSTOM_PROTOCOL_ORIGIN}/${encodeURIComponent(handle)}`;
}

function base64ToText(base64: string): string {
  // `atob` gives a "binary string" (one UTF-16 code unit per decoded byte, not real text);
  // `Uint8Array.from` + `TextDecoder` is the standard, correct way to turn that into the UTF-8
  // string it actually encodes — a plain `atob(...)` result would mis-decode any non-ASCII
  // character LilyPond's SVG output contains (accented lyrics, a composer's name).
  const binary = atob(base64);
  const bytes = Uint8Array.from(binary, (char) => char.charCodeAt(0));
  return new TextDecoder('utf-8').decode(bytes);
}

/** The hot path: `fetch()` against the custom `lilyforge-artifact://` protocol. Rejects if the
 * protocol is not registered (a non-Tauri host) or the artifact is unavailable (a non-2xx
 * response — `main.rs`'s protocol handler's own documented 404 case). */
async function fetchArtifactViaProtocol(handle: string): Promise<FetchedArtifact> {
  const response = await fetch(artifactProtocolUrl(handle));
  if (!response.ok) {
    throw new Error(`artifact ${handle} is not available (status ${String(response.status)})`);
  }
  const contentType = response.headers.get('content-type') ?? 'application/octet-stream';
  const text = await response.text();
  return { contentType, text };
}

/** The fallback path: `build/fetch-artifact` over the ordinary bridge dispatcher. */
export async function fetchArtifactViaDispatcher(
  client: BridgeClient,
  handle: string,
): Promise<FetchedArtifact> {
  const result = await client.request<
    buildFetchArtifact.FetchArtifactParamsDto,
    buildArtifactBytes.ArtifactBytesDto
  >('build/fetch-artifact', { handle });
  return {
    contentType: result['content-type'],
    text: base64ToText(result['bytes-base64']),
  };
}

/** A short-lived, session-scoped 256-entry LRU cache of fetched artifact text, keyed by handle —
 * The preview's own *Data models* section: "an ordinary frontend cache of
 * already-fetched bytes, not a second content-addressed store duplicating `lilybuild`'s." Module-
 * level rather than a zustand store: this is a pure memoisation of network-shaped work, not
 * application state anything renders a decision from — nothing ever reads "is this cached" to
 * decide what to show, only to avoid re-fetching. Cleared on demand ({@link clearArtifactCache}),
 * for a project switch (a fresh session, a fresh cache) — never invalidated by content change,
 * since a handle is content-addressed (`ArtifactHandleDto::id`'s own doc: identical content always
 * yields the same handle, so a cached entry can never go stale under its own handle).
 */
const sessionCache = new Map<string, Promise<FetchedArtifact>>();
const MAX_SESSION_CACHE_ENTRIES = 256;

/**
 * Fetch (and cache) one artifact's text by its opaque handle. Tries the direct `fetch()` hot path
 * first; falls back to the bridge dispatcher only if that fails and `client` is available — a
 * `client` of `undefined` (no bridge connected yet) simply surfaces the protocol failure, which is
 * the honest state to report.
 */
export function fetchArtifactText(
  handle: string,
  client: BridgeClient | undefined,
): Promise<FetchedArtifact> {
  const cached = sessionCache.get(handle);
  if (cached) {
    // Map insertion order is the LRU list. Refresh a hit so sustained navigation among nearby
    // pages does not evict the working set while old builds fall out first.
    sessionCache.delete(handle);
    sessionCache.set(handle, cached);
    return cached;
  }

  const promise = fetchArtifactViaProtocol(handle).catch((protocolError: unknown) => {
    if (!client) {
      throw protocolError;
    }
    return fetchArtifactViaDispatcher(client, handle);
  });

  // A failed fetch must not poison the cache permanently — an artifact confirmed unavailable
  // right now might resolve on a retry after a transient hiccup (the fallback dispatcher itself
  // still running, a slow protocol registration at cold start).
  promise.catch(() => {
    if (sessionCache.get(handle) === promise) {
      sessionCache.delete(handle);
    }
  });

  sessionCache.set(handle, promise);
  while (sessionCache.size > MAX_SESSION_CACHE_ENTRIES) {
    const oldest = sessionCache.keys().next().value;
    if (oldest === undefined) {
      break;
    }
    sessionCache.delete(oldest);
  }
  return promise;
}

/** Drop every cached artifact — called on a project switch, matching the "short-lived,
 * session-scoped" contract: nothing here is meant to survive past the session that produced it. */
export function clearArtifactCache(): void {
  sessionCache.clear();
}
