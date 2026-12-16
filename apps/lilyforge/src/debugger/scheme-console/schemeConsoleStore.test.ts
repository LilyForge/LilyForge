// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { BridgeClient } from '../../bridge/client.js';
import { EMPTY_BREAKPOINT_FILTER, useSchemeConsoleStore } from './schemeConsoleStore.js';

function mockClient(): { client: BridgeClient; request: ReturnType<typeof vi.fn> } {
  const request = vi.fn();
  const requestCancellable = vi.fn((method: string, params: unknown) => ({
    id: 1,
    result: request(method, params) as Promise<unknown>,
    cancel: vi.fn(),
  }));
  return { client: { request, requestCancellable } as unknown as BridgeClient, request };
}

beforeEach(() => {
  useSchemeConsoleStore.setState({
    capability: null,
    capabilityError: null,
    expression: '',
    timeoutSecs: undefined,
    evalStatus: 'idle',
    evalError: null,
    evalResult: null,
    breakpointFilter: EMPTY_BREAKPOINT_FILTER,
    breakpointsStatus: 'idle',
    breakpointsResult: null,
  });
});

describe('loadCapability', () => {
  it('fetches and stores the platform capability', async () => {
    const { client, request } = mockClient();
    const capability = { os: 'macos', mechanisms: [], summary: 'x' };
    request.mockResolvedValue(capability);

    await useSchemeConsoleStore.getState().loadCapability(client);

    expect(request).toHaveBeenCalledWith('trace/platform-capability', undefined);
    expect(useSchemeConsoleStore.getState().capability).toEqual(capability);
  });

  it('degrades to a capability error rather than throwing uncaught', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('no bridge connected'));

    await useSchemeConsoleStore.getState().loadCapability(client);

    expect(useSchemeConsoleStore.getState().capability).toBeNull();
    expect(useSchemeConsoleStore.getState().capabilityError).toBe('no bridge connected');
  });
});

describe('evaluate', () => {
  it('dispatches trace/eval with the current expression and trust flag', async () => {
    const { client, request } = mockClient();
    const result = { stdout: '', stderr: '', diagnostics: [], 'duration-ms': 1, completeness: { kind: 'complete' } };
    request.mockResolvedValue(result);
    useSchemeConsoleStore.getState().setExpression('(+ 1 2)');

    const returned = await useSchemeConsoleStore.getState().evaluate(client, false);

    expect(request).toHaveBeenCalledWith('trace/eval', {
      expression: '(+ 1 2)',
      trust: false,
      entry: undefined,
      profile: undefined,
      'timeout-secs': undefined,
    });
    expect(returned).toEqual(result);
    expect(useSchemeConsoleStore.getState().evalStatus).toBe('evaluated');
  });

  it('cancelEvaluation calls the in-flight request-cancellable cancel() closure', () => {
    const neverResolves = new Promise<never>(() => { /* never resolves */ });
    const cancel = vi.fn();
    const requestCancellable = vi.fn(() => ({ id: 1, result: neverResolves, cancel }));
    const client = { requestCancellable } as unknown as BridgeClient;

    void useSchemeConsoleStore.getState().evaluate(client, false);
    // The cancel closure is captured synchronously, before the (never-resolving) request settles.
    useSchemeConsoleStore.getState().cancelEvaluation();
    expect(cancel).toHaveBeenCalledTimes(1);
  });

  it('cancelEvaluation is a harmless no-op with nothing in flight', () => {
    expect(() => { useSchemeConsoleStore.getState().cancelEvaluation(); }).not.toThrow();
  });

  it('sets an error status and rethrows on refusal, so withTrustConfirmation can react', async () => {
    const { client, request } = mockClient();
    const refusal = new Error('evaluation refused');
    request.mockRejectedValue(refusal);

    await expect(useSchemeConsoleStore.getState().evaluate(client, false)).rejects.toBe(refusal);
    expect(useSchemeConsoleStore.getState().evalStatus).toBe('error');
    expect(useSchemeConsoleStore.getState().evalError).toBe('evaluation refused');
  });
});

describe('runBreakpoints', () => {
  it('resolves the filter into a spec, splitting the context prefix on /', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ snapshots: [], completeness: { kind: 'complete' } });
    useSchemeConsoleStore.getState().setBreakpointFilter({
      grobType: 'NoteHead',
      property: 'color',
      contextPrefix: 'Voice=one/Staff',
      hitCount: '3',
    });

    await useSchemeConsoleStore.getState().runBreakpoints(client);

    expect(request).toHaveBeenCalledWith('trace/breakpoints', {
      spec: {
        'grob-type': 'NoteHead',
        property: 'color',
        'context-prefix': ['Voice=one', 'Staff'],
        'hit-count': 3,
      },
      entry: undefined,
      profile: undefined,
    });
    expect(useSchemeConsoleStore.getState().breakpointsStatus).toBe('done');
  });

  it('leaves every unset filter field out of the spec', async () => {
    const { client, request } = mockClient();
    request.mockResolvedValue({ snapshots: [], completeness: { kind: 'complete' } });

    await useSchemeConsoleStore.getState().runBreakpoints(client);

    expect(request).toHaveBeenCalledWith('trace/breakpoints', {
      spec: {
        'grob-type': undefined,
        property: undefined,
        'context-prefix': undefined,
        'hit-count': undefined,
      },
      entry: undefined,
      profile: undefined,
    });
  });

  it('degrades to an error status rather than throwing', async () => {
    const { client, request } = mockClient();
    request.mockRejectedValue(new Error('boom'));
    await useSchemeConsoleStore.getState().runBreakpoints(client);
    expect(useSchemeConsoleStore.getState().breakpointsStatus).toBe('error');
  });
});
