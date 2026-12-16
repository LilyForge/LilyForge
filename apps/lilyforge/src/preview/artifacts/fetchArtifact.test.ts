// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { clearArtifactCache, fetchArtifactText, fetchArtifactViaDispatcher } from './fetchArtifact.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

// `fetchArtifactViaProtocol` always calls the real `fetch()` with a plain template-string URL
// (never a `Request`/`URL` object) — the mock's own signature is narrowed to that same shape
// rather than accepting the full `typeof fetch` union, which would need a `String(input)` call
// `no-base-to-string` cannot prove is meaningful for every member of it.
function mockFetch(impl: (input: string) => Promise<Response>): void {
  vi.stubGlobal('fetch', vi.fn(impl));
}

function textResponse(body: string, contentType: string, ok = true, status = 200): Response {
  return {
    ok,
    status,
    headers: { get: (name: string) => (name.toLowerCase() === 'content-type' ? contentType : null) },
    text: () => Promise.resolve(body),
  } as unknown as Response;
}

describe('fetchArtifactText', () => {
  beforeEach(() => {
    clearArtifactCache();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    clearArtifactCache();
  });

  it('fetches via the custom protocol when it succeeds, never touching the dispatcher', async () => {
    mockFetch((input) => {
      expect(input).toBe('lilyforge-artifact://localhost/abc123');
      return Promise.resolve(textResponse('<svg>ok</svg>', 'image/svg+xml'));
    });
    const { client, request } = mockClient();

    const result = await fetchArtifactText('abc123', client);
    expect(result).toEqual({ contentType: 'image/svg+xml', text: '<svg>ok</svg>' });
    expect(request).not.toHaveBeenCalled();
  });

  // Windows. A custom scheme has no single origin across platforms:
  // Tauri v2 serves it as `scheme://localhost/…` on macOS/Linux but as
  // `http://scheme.localhost/…` on Windows. This module hardcoded the first form, so on Windows
  // the protocol `fetch()` could never resolve — and the dispatcher fallback below swallowed it
  // completely, leaving previews rendering correctly while silently paying base64-in-JSON per page.
  // These stubs mirror Tauri's own injected `convertFileSrc` (`tauri-2.11.5/scripts/core.js`),
  // which is templated with the real `osName` at build time.
  function stubTauriConvertFileSrc(osName: 'windows' | 'macos'): void {
    // Stubbing the one global Tauri injects, not a rebuilt `window`: under jsdom `vi.stubGlobal`
    // defines the property on `window` itself, so the module under test sees it exactly as it
    // would in the real webview, and `vi.unstubAllGlobals()` in `afterEach` removes it again.
    vi.stubGlobal('__TAURI_INTERNALS__', {
      convertFileSrc: (filePath: string, protocol = 'asset') => {
        const path = encodeURIComponent(filePath);
        return osName === 'windows'
          ? `http://${protocol}.localhost/${path}`
          : `${protocol}://localhost/${path}`;
      },
    });
  }

  it('addresses the Windows-mapped custom-protocol origin when Tauri reports Windows', async () => {
    stubTauriConvertFileSrc('windows');
    mockFetch((input) => {
      expect(input).toBe('http://lilyforge-artifact.localhost/abc123');
      return Promise.resolve(textResponse('<svg>win</svg>', 'image/svg+xml'));
    });
    const { client, request } = mockClient();

    const result = await fetchArtifactText('abc123', client);
    expect(result.text).toBe('<svg>win</svg>');
    // The point of the fix: the protocol path actually served it, so the dispatcher stayed unused.
    expect(request).not.toHaveBeenCalled();
  });

  it('keeps the scheme-origin form on platforms that use it', async () => {
    stubTauriConvertFileSrc('macos');
    mockFetch((input) => {
      expect(input).toBe('lilyforge-artifact://localhost/abc123');
      return Promise.resolve(textResponse('<svg>mac</svg>', 'image/svg+xml'));
    });
    const { client, request } = mockClient();

    expect((await fetchArtifactText('abc123', client)).text).toBe('<svg>mac</svg>');
    expect(request).not.toHaveBeenCalled();
  });

  it('falls back to the dispatcher when the custom protocol is unavailable', async () => {
    mockFetch(() => Promise.reject(new Error('unknown scheme')));
    const { client, request } = mockClient();
    request.mockResolvedValue({
      'content-type': 'image/svg+xml',
      // base64 for "<svg>fallback</svg>"
      'bytes-base64': btoa('<svg>fallback</svg>'),
    });

    const result = await fetchArtifactText('handle-2', client);
    expect(result).toEqual({ contentType: 'image/svg+xml', text: '<svg>fallback</svg>' });
    expect(request).toHaveBeenCalledWith('build/fetch-artifact', { handle: 'handle-2' });
  });

  it('falls back when the custom protocol responds with a non-2xx status (the documented 404 case)', async () => {
    mockFetch(() => Promise.resolve(textResponse('', 'text/plain', false, 404)));
    const { client, request } = mockClient();
    request.mockResolvedValue({
      'content-type': 'image/svg+xml',
      'bytes-base64': btoa('<svg>still-here</svg>'),
    });

    const result = await fetchArtifactText('handle-3', client);
    expect(result.text).toBe('<svg>still-here</svg>');
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('surfaces the protocol failure directly when no bridge client is available', async () => {
    mockFetch(() => Promise.reject(new Error('unknown scheme')));
    await expect(fetchArtifactText('handle-4', undefined)).rejects.toThrow('unknown scheme');
  });

  it('caches a successful fetch, never calling fetch() twice for the same handle', async () => {
    const fetchImpl = vi.fn(() => Promise.resolve(textResponse('<svg>once</svg>', 'image/svg+xml')));
    vi.stubGlobal('fetch', fetchImpl);
    const { client } = mockClient();

    const first = await fetchArtifactText('handle-5', client);
    const second = await fetchArtifactText('handle-5', client);
    expect(first).toEqual(second);
    expect(fetchImpl).toHaveBeenCalledTimes(1);
  });

  it('does not cache a failed fetch, so a later call can retry', async () => {
    let attempt = 0;
    mockFetch(() => {
      attempt += 1;
      if (attempt === 1) {
        return Promise.reject(new Error('transient'));
      }
      return Promise.resolve(textResponse('<svg>retried</svg>', 'image/svg+xml'));
    });
    // No client: the first call's protocol failure surfaces directly (nothing to fall back to).
    await expect(fetchArtifactText('handle-6', undefined)).rejects.toThrow('transient');
    const result = await fetchArtifactText('handle-6', undefined);
    expect(result.text).toBe('<svg>retried</svg>');
    expect(attempt).toBe(2);
  });

  it('bounds retained artifact promises across repeated build and preview cycles', async () => {
    const fetchImpl = vi.fn((input: string) =>
      Promise.resolve(textResponse(`<svg>${input}</svg>`, 'image/svg+xml')),
    );
    vi.stubGlobal('fetch', fetchImpl);

    for (let index = 0; index < 300; index += 1) {
      await fetchArtifactText(`cycle-${String(index)}`, undefined);
    }
    expect(fetchImpl).toHaveBeenCalledTimes(300);

    // The newest handle remains in the bounded working set; the oldest has been evicted and is
    // fetched again. This asserts the ownership bound without exposing a test-only cache API.
    await fetchArtifactText('cycle-299', undefined);
    expect(fetchImpl).toHaveBeenCalledTimes(300);
    await fetchArtifactText('cycle-0', undefined);
    expect(fetchImpl).toHaveBeenCalledTimes(301);
  });

  it('decodes non-ASCII bytes correctly through the dispatcher fallback', async () => {
    const text = '<svg><text>Träumerei — 世界</text></svg>';
    const bytes = new TextEncoder().encode(text);
    const binary = Array.from(bytes, (byte) => String.fromCharCode(byte)).join('');
    const result = await fetchArtifactViaDispatcher(
      { request: () => Promise.resolve({ 'content-type': 'image/svg+xml', 'bytes-base64': btoa(binary) }) } as unknown as BridgeClient,
      'handle-7',
    );
    expect(result.text).toBe(text);
  });
});
