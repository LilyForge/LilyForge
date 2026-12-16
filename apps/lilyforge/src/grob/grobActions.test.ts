// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import type { LspClient } from '../editor/lsp/LspClient.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import {
  fetchOverlayScene,
  findGrobSource,
  hitTestGrobHits,
  hitTestGrobs,
  inspectGrob,
  openGrobAtSource,
  queryGrobs,
} from './grobActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

const sampleGrobId = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice=one', 'Staff'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

describe('hitTestGrobHits', () => {
  it('pairs each grob with the box at the same position in the answer', async () => {
    const { client, request } = mockClient();
    const box = { min: { x: 1, y: 2 }, max: { x: 3, y: 4 } };
    request.mockResolvedValue({ grobs: [sampleGrobId], boxes: [box] });

    const result = await hitTestGrobHits(client, 'build-1', 1, { x: 2, y: 3 }, 1);

    expect(result).toEqual([{ grob: sampleGrobId, box }]);
  });

  it('leaves the box undefined when the backend sent none', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ grobs: [sampleGrobId] });

    const result = await hitTestGrobHits(client, 'build-1', 1, { x: 2, y: 3 }, 1);

    expect(result).toEqual([{ grob: sampleGrobId, box: undefined }]);
  });
});

describe('hitTestGrobs', () => {
  it('dispatches grob/hit-test with the point and radius, and returns every grob found', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ grobs: [sampleGrobId] });

    const result = await hitTestGrobs(client, 'build-1', 0, { x: 12.5, y: 4.25 }, 1.5);

    expect(request).toHaveBeenCalledWith('grob/hit-test', {
      build: 'build-1',
      page: 0,
      point: { x: 12.5, y: 4.25 },
      radius: 1.5,
    });
    expect(result).toEqual([sampleGrobId]);
  });

  it('returns an empty array, not throwing, when nothing is found', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ grobs: [] });
    const result = await hitTestGrobs(client, 'build-1', 0, { x: 0, y: 0 }, 1);
    expect(result).toEqual([]);
  });
});

describe('inspectGrob', () => {
  it('dispatches grob/inspect and returns the detail', async () => {
    const { client, request } = mockClient();
    const detail = { summary: { id: sampleGrobId, kind: 'NoteHead', interfaces: [], page: 0 } };
    request.mockResolvedValue({ detail });

    const result = await inspectGrob(client, 'build-1', sampleGrobId);

    expect(request).toHaveBeenCalledWith('grob/inspect', { build: 'build-1', id: sampleGrobId });
    expect(result).toEqual(detail);
  });

  it('returns null, not throwing, when the grob is not in this build', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    const result = await inspectGrob(client, 'build-1', sampleGrobId);
    expect(result).toBeNull();
  });
});

describe('queryGrobs', () => {
  it('dispatches grob/query with the build id and every filter field', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ grobs: [] });

    await queryGrobs(client, 'build-1', { kind: 'NoteHead', page: 0 });

    expect(request).toHaveBeenCalledWith('grob/query', {
      build: 'build-1',
      kind: 'NoteHead',
      page: 0,
    });
  });

  it('returns every matching grob summary', async () => {
    const { client, request } = mockClient();
    const grobs = [{ id: sampleGrobId, kind: 'NoteHead', interfaces: [], page: 0 }];
    request.mockResolvedValue({ grobs });
    const result = await queryGrobs(client, 'build-1', {});
    expect(result).toEqual(grobs);
  });
});

describe('findGrobSource', () => {
  it('dispatches grob/source and returns the response', async () => {
    const { client, request } = mockClient();
    const position = { uri: 'file:///scores/score.ly', position: { line: 0, character: 2 } };
    request.mockResolvedValue({ position });

    const result = await findGrobSource(client, 'build-1', sampleGrobId);

    expect(request).toHaveBeenCalledWith('grob/source', { build: 'build-1', id: sampleGrobId });
    expect(result).toEqual({ position });
  });
});

describe('openGrobAtSource', () => {
  it('says so when there is nowhere to go', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    useNotificationsStore.setState({ toasts: [], history: [] });

    await openGrobAtSource(client, {} as LspClient, '/scores', 'build-1', sampleGrobId, 'group-1');

    expect(useNotificationsStore.getState().toasts.map((toast) => toast.title)).toEqual([
      'NoteHead has no place in the source',
    ]);
  });
});

describe('fetchOverlayScene', () => {
  it('dispatches geometry/scene with an optional viewport', async () => {
    const { client, request } = mockClient();
    const scene = { page: 0, primitives: [] };
    request.mockResolvedValue(scene);

    const result = await fetchOverlayScene(client, 'build-1', 0);

    expect(request).toHaveBeenCalledWith('geometry/scene', {
      build: 'build-1',
      page: 0,
      viewport: undefined,
    });
    expect(result).toEqual(scene);
  });

  it('passes the viewport through unmodified when given', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ page: 0, primitives: [] });
    const viewport = { min: { x: 0, y: 0 }, max: { x: 10, y: 10 } };

    await fetchOverlayScene(client, 'build-1', 0, viewport);

    expect(request).toHaveBeenCalledWith('geometry/scene', { build: 'build-1', page: 0, viewport });
  });
});
