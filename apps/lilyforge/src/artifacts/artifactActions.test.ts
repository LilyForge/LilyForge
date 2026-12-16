// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import type { ArtifactRecord } from '../stores/artifactStore.js';
import {
  artifactActions,
  artifactTarget,
  canCompare,
  formatSize,
  isPreviewable,
  kindLabel,
  resolveArtifactPath,
} from './artifactActions.js';

const t = (key: string): string => key;

function record(overrides: Partial<ArtifactRecord> = {}): ArtifactRecord {
  return {
    id: 'handle-1',
    name: 'score.svg',
    format: 'svg',
    kind: { kind: 'page', number: 3 },
    size: 2048,
    state: 'current',
    'build-id': 'b1',
    'built-at-unix-ms': 1_700_000_000_000,
    'diagnostic-count': 0,
    'entry-name': 'Full score',
    profile: 'draft',
    role: 'score',
    status: { status: 'succeeded' },
    'target-id': 'score.ly::draft',
    'toolchain-binary': '/usr/bin/lilypond',
    'toolchain-version': '2.24.4',
    ...overrides,
  };
}

describe('artifactTarget', () => {
  it('names the opaque handle and nothing else', () => {
    expect(artifactTarget(record())).toEqual({ kind: 'artifact', id: 'handle-1' });
  });
});

describe('isPreviewable', () => {
  it('accepts a rendered page format', () => {
    for (const format of ['svg', 'pdf', 'png', 'SVG']) {
      expect(isPreviewable(record({ format }))).toBe(true);
    }
  });

  it('declines a log, a MIDI file and the build manifest', () => {
    for (const format of ['log', 'midi', 'json']) {
      expect(isPreviewable(record({ format }))).toBe(false);
    }
  });

  it('declines an artifact that is no longer there', () => {
    expect(isPreviewable(record({ state: 'missing' }))).toBe(false);
    expect(isPreviewable(record({ state: 'superseded' }))).toBe(false);
  });
});

describe('canCompare', () => {
  it('accepts two rendered builds of the same target', () => {
    expect(canCompare(record(), record({ 'build-id': 'b2', id: 'h2' }))).toBe(true);
  });

  it('declines an artifact against itself', () => {
    expect(canCompare(record(), record())).toBe(false);
  });

  it('declines two different targets — their differences are not a regression', () => {
    expect(
      canCompare(record(), record({ 'build-id': 'b2', 'target-id': 'part.ly::draft' })),
    ).toBe(false);
  });

  it('declines anything not rendered', () => {
    expect(canCompare(record(), record({ 'build-id': 'b2', format: 'log' }))).toBe(false);
  });
});

describe('artifactActions', () => {
  it('omits every action the caller did not supply a handler for', () => {
    const ids = artifactActions(t, { onCopyPath: vi.fn() }).map((action) => action.id);
    expect(ids).toEqual(['copyPath']);
  });

  it('lists them in menu order when everything is available', () => {
    const noop = vi.fn();
    const ids = artifactActions(t, {
      onPreview: noop,
      onOpenExternally: noop,
      onReveal: noop,
      onPrint: noop,
      onCopyPath: noop,
      onExport: noop,
      onCompare: noop,
    }).map((action) => action.id);
    expect(ids).toEqual(['preview', 'open', 'reveal', 'print', 'copyPath', 'export', 'compare']);
  });

  it('always offers copy-path, which needs no capability grant', () => {
    expect(artifactActions(t, { onCopyPath: vi.fn() })).toHaveLength(1);
  });
});

describe('resolveArtifactPath', () => {
  it('asks the backend to resolve the handle, never sending a path', async () => {
    const request = vi.fn().mockResolvedValue({ path: '/out/score.svg', exists: true, 'is-directory': false });
    const path = await resolveArtifactPath({ request } as never, record());
    expect(request).toHaveBeenCalledWith('platform/resolve', {
      target: { kind: 'artifact', id: 'handle-1' },
    });
    expect(path).toBe('/out/score.svg');
  });

  it('is null for a file that has been cleaned away', async () => {
    const request = vi.fn().mockResolvedValue({ path: '/out/score.svg', exists: false, 'is-directory': false });
    expect(await resolveArtifactPath({ request } as never, record())).toBeNull();
  });
});

describe('formatSize', () => {
  it('keeps small sizes in bytes', () => {
    expect(formatSize(0)).toBe('0 B');
    expect(formatSize(1023)).toBe('1023 B');
  });

  it('steps up a unit at a time', () => {
    expect(formatSize(2048)).toBe('2.0 KB');
    expect(formatSize(1024 * 1024 * 3.5)).toBe('3.5 MB');
    expect(formatSize(1024 ** 3 * 2)).toBe('2.0 GB');
  });

  it('drops the decimal once the number is wide enough to read without it', () => {
    expect(formatSize(1024 * 512)).toBe('512 KB');
  });
});

describe('kindLabel', () => {
  it('numbers a page', () => {
    expect(kindLabel(t, record({ kind: { kind: 'page', number: 7 } }))).toBe('artifacts.kind.page 7');
  });

  it('names every other kind by its own word', () => {
    expect(kindLabel(t, record({ kind: { kind: 'midi' } }))).toBe('artifacts.kind.midi');
    expect(kindLabel(t, record({ kind: { kind: 'other' } }))).toBe('artifacts.kind.other');
  });
});
