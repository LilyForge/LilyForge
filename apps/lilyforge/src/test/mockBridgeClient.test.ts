// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';
import { createMockBridgeClient } from './mockBridgeClient.js';

describe('createMockBridgeClient', () => {
  it('resolves a plain-value handler', async () => {
    const client = createMockBridgeClient({ 'project/recent': { projects: [] } });
    await expect(client.request('project/recent', undefined)).resolves.toEqual({ projects: [] });
  });

  it('resolves a function handler with the call params', async () => {
    const client = createMockBridgeClient({
      'trace/provenance': (params: unknown) => ({ echoed: params }),
    });
    await expect(client.request('trace/provenance', { grob: 'x' })).resolves.toEqual({
      echoed: { grob: 'x' },
    });
  });

  it('rejects with a real BridgeRequestError for an unmocked method, not a plain object', async () => {
    // Real instances, not lookalikes, matter here: `trust/isTrustRefusal.ts` and every other
    // app-level catch block that distinguishes bridge failures from other errors checks
    // `error instanceof BridgeRequestError`.
    const client = createMockBridgeClient({});
    await expect(client.request('build/run', undefined)).rejects.toBeInstanceOf(BridgeRequestError);
    await expect(client.request('build/run', undefined)).rejects.toMatchObject({
      code: 'method-not-found',
    });
  });
});
