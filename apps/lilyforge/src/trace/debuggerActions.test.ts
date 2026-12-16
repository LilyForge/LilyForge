// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../bridge/client.js';
import {
  queryCollisions,
  querySpacing,
  queryBreakAnalysis,
  queryDiff,
  queryExplanation,
  evalScheme,
  queryBreakpoints,
  queryPlatformCapability,
} from './debuggerActions.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  return { client: { request } as unknown as BridgeClient, request };
}

describe('queryCollisions', () => {
  it('dispatches trace/collisions with every option and returns the findings', async () => {
    const { client, request } = mockClient();
    const collisions = [{ participants: [], contact: 'collision', kind: { kind: 'note-stem' }, penetration: -0.2, interval: { start: 0, end: 1 }, severity: 'medium', evidence: [], completeness: { kind: 'complete' } }];
    request.mockResolvedValue({ collisions });

    const result = await queryCollisions(client, 'build-1', {
      page: 1,
      proximityThreshold: 0.5,
      axis: 'vertical',
    });

    expect(request).toHaveBeenCalledWith('trace/collisions', {
      build: 'build-1',
      page: 1,
      'proximity-threshold': 0.5,
      'severity-thresholds': undefined,
      axis: 'vertical',
    });
    expect(result).toEqual(collisions);
  });

  it('returns an empty array, not throwing, when the build is unindexed', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ collisions: [] });
    const result = await queryCollisions(client, 'build-1');
    expect(result).toEqual([]);
  });
});

describe('querySpacing', () => {
  it('dispatches trace/spacing and returns the analysis', async () => {
    const { client, request } = mockClient();
    const analysis = { columns: [], classification: 'unknown', completeness: { kind: 'complete' } };
    request.mockResolvedValue({ analysis });

    const result = await querySpacing(client, 'build-1', 0);

    expect(request).toHaveBeenCalledWith('trace/spacing', { build: 'build-1', system: 0 });
    expect(result).toEqual(analysis);
  });

  it('returns null when the build is unindexed', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    expect(await querySpacing(client, 'build-1')).toBeNull();
  });
});

describe('queryBreakAnalysis', () => {
  it('dispatches trace/break-analysis with the requested scope', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    await queryBreakAnalysis(client, 'build-1', 'page');
    expect(request).toHaveBeenCalledWith('trace/break-analysis', { build: 'build-1', scope: 'page' });
  });
});

describe('queryDiff', () => {
  it('dispatches trace/diff with both build ids and an optional policy', async () => {
    const { client, request } = mockClient();
    const diff = { changes: [], 'by-page': {}, completeness: { kind: 'complete' }, 'policy-result': { violations: [], passed: true } };
    request.mockResolvedValue({ diff });

    const policy = { tolerance: 0.02 };
    const result = await queryDiff(client, 'build-1', 'build-2', policy);

    expect(request).toHaveBeenCalledWith('trace/diff', {
      'before-build': 'build-1',
      'after-build': 'build-2',
      policy,
    });
    expect(result).toEqual(diff);
  });

  it('propagates a refusal (e.g. staff-size mismatch) rather than swallowing it as null', async () => {
    const { client, request } = mockClient();
    const refusal = new Error('staff size differs between builds');
    request.mockRejectedValue(refusal);
    await expect(queryDiff(client, 'build-1', 'build-2')).rejects.toBe(refusal);
  });
});

describe('queryExplanation', () => {
  it('dispatches trace/explain with every option', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({});
    await queryExplanation(client, 'build-1', { page: 2, proximityThreshold: 0.3, compareWith: 'build-2' });
    expect(request).toHaveBeenCalledWith('trace/explain', {
      build: 'build-1',
      page: 2,
      'proximity-threshold': 0.3,
      'compare-with': 'build-2',
    });
  });
});

describe('evalScheme', () => {
  it('dispatches trace/eval with the trust flag and options', async () => {
    const { client, request } = mockClient();
    const evalResult = { stdout: '', stderr: '', diagnostics: [], 'duration-ms': 5, completeness: { kind: 'complete' } };
    request.mockResolvedValue(evalResult);

    const result = await evalScheme(client, '(+ 1 2)', true, { entry: 'score.ly', timeoutSecs: 5 });

    expect(request).toHaveBeenCalledWith('trace/eval', {
      expression: '(+ 1 2)',
      trust: true,
      entry: 'score.ly',
      profile: undefined,
      'timeout-secs': 5,
    });
    expect(result).toEqual(evalResult);
  });
});

describe('queryBreakpoints', () => {
  it('dispatches trace/breakpoints with the spec and optional entry/profile', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ snapshots: [], completeness: { kind: 'complete' } });

    const spec = { 'grob-type': 'NoteHead', property: 'color' };
    await queryBreakpoints(client, spec, { entry: 'score.ly' });

    expect(request).toHaveBeenCalledWith('trace/breakpoints', {
      spec,
      entry: 'score.ly',
      profile: undefined,
    });
  });
});

describe('queryPlatformCapability', () => {
  it('dispatches trace/platform-capability with no params', async () => {
    const { client, request } = mockClient();
    const capability = { os: 'macos', mechanisms: [], summary: 'x' };
    request.mockResolvedValue(capability);

    const result = await queryPlatformCapability(client);

    expect(request).toHaveBeenCalledWith('trace/platform-capability', undefined);
    expect(result).toEqual(capability);
  });
});
