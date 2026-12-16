// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import { fetchProvenance, proposeOverride, verifyOverride } from './traceActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

const sampleGrobId = {
  'grob-type': 'NoteHead',
  'context-path': ['Voice=one'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
};

describe('fetchProvenance', () => {
  it('dispatches trace/provenance with the build, source, grob and property path', async () => {
    const { client, request } = mockClient();
    const chain = { grob: sampleGrobId, 'property-path': ['color'], contributions: [], completeness: { kind: 'complete' } };
    request.mockResolvedValue({ chain });

    const result = await fetchProvenance(client, 'build-1', 'file:///score.ly', sampleGrobId, ['color']);

    expect(request).toHaveBeenCalledWith('trace/provenance', {
      build: 'build-1',
      source: 'file:///score.ly',
      grob: sampleGrobId,
      'property-path': ['color'],
    });
    expect(result).toEqual(chain);
  });

  it('returns null, not throwing, when there is no chain', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    const result = await fetchProvenance(client, 'build-1', 'file:///score.ly', sampleGrobId, ['color']);
    expect(result).toBeNull();
  });

  it('passes with-trace/entry/profile through when the caller requests a trace-collecting rebuild', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});

    await fetchProvenance(client, 'build-1', 'file:///score.ly', sampleGrobId, ['color'], {
      withTrace: true,
      entry: 'score.ly',
      profile: 'default',
    });

    expect(request).toHaveBeenCalledWith('trace/provenance', {
      build: 'build-1',
      source: 'file:///score.ly',
      grob: sampleGrobId,
      'property-path': ['color'],
      'with-trace': true,
      entry: 'score.ly',
      profile: 'default',
    });
  });
});

describe('proposeOverride', () => {
  it('dispatches trace/propose and returns the proposal', async () => {
    const { client, request } = mockClient();
    const proposal = { form: 'tweak', diff: '', edits: [], file: 'file:///score.ly', 'protected-non-targets': [], verification: { kind: 'not-run' }, 'source-revision': 1 };
    request.mockResolvedValue({ proposal });

    const requestDto = {
      grob: sampleGrobId,
      'property-path': ['color'],
      'desired-value': { kind: 'symbol' as const, value: 'red' },
      intent: { kind: 'single-object' as const },
    };
    const result = await proposeOverride(client, 'build-1', 'file:///score.ly', requestDto);

    expect(request).toHaveBeenCalledWith('trace/propose', {
      build: 'build-1',
      source: 'file:///score.ly',
      request: requestDto,
    });
    expect(result).toEqual(proposal);
  });

  it('returns null, not throwing, when the backend refuses the request', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    const result = await proposeOverride(client, 'build-1', 'file:///score.ly', {
      grob: sampleGrobId,
      'property-path': ['color'],
      'desired-value': { kind: 'symbol', value: 'red' },
      intent: { kind: 'single-object' },
    });
    expect(result).toBeNull();
  });
});

describe('verifyOverride', () => {
  it('dispatches trace/verify with the optional entry/profile', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});

    const requestDto = {
      grob: sampleGrobId,
      'property-path': ['color'],
      'desired-value': { kind: 'symbol' as const, value: 'red' },
      intent: { kind: 'single-object' as const },
    };
    await verifyOverride(client, 'build-1', 'file:///score.ly', requestDto, 'score.ly', 'default');

    expect(request).toHaveBeenCalledWith('trace/verify', {
      build: 'build-1',
      source: 'file:///score.ly',
      request: requestDto,
      entry: 'score.ly',
      profile: 'default',
    });
  });
});
