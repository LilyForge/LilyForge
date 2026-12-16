// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import { isDirty, useManifestStore, type Manifest, type ManifestRead } from './manifestStore.js';

function manifest(overrides: Partial<Manifest> = {}): Manifest {
  return {
    name: 'piece',
    'output-dir': 'out',
    title: null,
    composer: null,
    description: null,
    tags: [],
    entries: [{ path: 'score.ly', name: 'Score', role: null, default: true }],
    profiles: [],
    exclude: [],
    'include-paths': [],
    'include-hidden': false,
    'lilypond-version': null,
    'default-profile': null,
    ...overrides,
  };
}

function read(overrides: Partial<ManifestRead> = {}): ManifestRead {
  return {
    manifest: manifest(),
    path: '/proj/lilyforge.toml',
    text: '# hand-written\n[project]\nname = "piece"\n',
    version: 1,
    'required-version': 1,
    synthetic: false,
    degraded: false,
    diagnostics: [],
    ...overrides,
  };
}

function client(request: ReturnType<typeof vi.fn>) {
  return { request } as never;
}

describe('manifestStore', () => {
  beforeEach(() => {
    useManifestStore.getState().reset();
  });

  it('loads the file and starts an independent draft', async () => {
    const request = vi.fn().mockResolvedValue(read());
    await useManifestStore.getState().load(client(request));

    const state = useManifestStore.getState();
    expect(state.status).toBe('loaded');
    // The draft must not alias the conflict base, or editing would rewrite what a save compares
    // against — and `isDirty` would then always answer false.
    expect(state.draft).not.toBe(state.loaded?.manifest);
    useManifestStore.getState().edit({ name: 'other' });
    expect(useManifestStore.getState().loaded?.manifest.name).toBe('piece');
  });

  it('edits only the keys it is given, so unmentioned keys travel back unchanged', async () => {
    const request = vi.fn().mockResolvedValue(read());
    await useManifestStore.getState().load(client(request));
    useManifestStore.getState().edit({ title: 'A Suite' });

    const draft = useManifestStore.getState().draft;
    expect(draft?.title).toBe('A Suite');
    expect(draft?.entries).toHaveLength(1);
    expect(draft?.['output-dir']).toBe('out');
  });

  it('is dirty only once something actually differs', async () => {
    const request = vi.fn().mockResolvedValue(read());
    await useManifestStore.getState().load(client(request));
    expect(isDirty(useManifestStore.getState())).toBe(false);
    useManifestStore.getState().edit({ title: 'A Suite' });
    expect(isDirty(useManifestStore.getState())).toBe(true);
    useManifestStore.getState().discard();
    expect(isDirty(useManifestStore.getState())).toBe(false);
  });

  it('sends the whole manifest and the exact base text it was built from', async () => {
    const request = vi
      .fn()
      .mockResolvedValueOnce(read())
      .mockResolvedValueOnce({ result: read({ manifest: manifest({ title: 'A Suite' }) }) });
    await useManifestStore.getState().load(client(request));
    useManifestStore.getState().edit({ title: 'A Suite' });
    const saved = await useManifestStore.getState().save(client(request));

    expect(saved).toBe(true);
    expect(request).toHaveBeenNthCalledWith(
      2,
      'manifest/write',
      expect.objectContaining({
        // The whole DTO, not a reduced object: a key the backend does not receive is a key it
        // would remove from the file.
        manifest: expect.objectContaining({
          title: 'A Suite',
          'output-dir': 'out',
          entries: [{ path: 'score.ly', name: 'Score', role: null, default: true }],
        }) as unknown,
        'base-text': read().text,
      }),
    );
  });

  it('adopts the re-read answer, never the input it sent', async () => {
    const normalised = read({ manifest: manifest({ name: 'normalised' }), text: 'new text' });
    const request = vi
      .fn()
      .mockResolvedValueOnce(read())
      .mockResolvedValueOnce({ result: normalised });
    await useManifestStore.getState().load(client(request));
    useManifestStore.getState().edit({ name: 'typed' });
    await useManifestStore.getState().save(client(request));

    expect(useManifestStore.getState().draft?.name).toBe('normalised');
    expect(useManifestStore.getState().loaded?.text).toBe('new text');
    expect(isDirty(useManifestStore.getState())).toBe(false);
  });

  it('reports a stale-base refusal as a conflict, keeping the edit', async () => {
    const request = vi
      .fn()
      .mockResolvedValueOnce(read())
      .mockRejectedValueOnce(
        new BridgeRequestError({
          code: 'invalid-request',
          message: 'the file changed on disk since it was read',
        }),
      );
    await useManifestStore.getState().load(client(request));
    useManifestStore.getState().edit({ title: 'A Suite' });
    const saved = await useManifestStore.getState().save(client(request));

    expect(saved).toBe(false);
    expect(useManifestStore.getState().conflict).toBe(true);
    // The user's work is still there — a refused save must not discard what it refused to write.
    expect(useManifestStore.getState().draft?.title).toBe('A Suite');
  });

  it('reports any other refusal as an error rather than as a conflict', async () => {
    const request = vi
      .fn()
      .mockResolvedValueOnce(read())
      .mockRejectedValueOnce(
        new BridgeRequestError({ code: 'invalid-request', message: 'entry path must not be empty' }),
      );
    await useManifestStore.getState().load(client(request));
    useManifestStore.getState().edit({ name: '' });
    await useManifestStore.getState().save(client(request));

    expect(useManifestStore.getState().conflict).toBe(false);
    expect(useManifestStore.getState().error?.message).toContain('entry path');
  });

  it('reports a failed read rather than showing an empty form', async () => {
    const request = vi.fn().mockRejectedValue(new Error('no project'));
    await useManifestStore.getState().load(client(request));
    expect(useManifestStore.getState().status).toBe('error');
    expect(useManifestStore.getState().draft).toBeNull();
  });
});
