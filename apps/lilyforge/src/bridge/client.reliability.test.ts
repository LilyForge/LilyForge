// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';
import {
  BridgeCancelledError,
  BridgeClient,
  BridgeDisconnectedError,
  BridgeTimeoutError,
  type Sender,
} from '@lilyforge/lilybridge-client';

class RecordingSender implements Sender {
  readonly frames: string[] = [];

  send(frame: string): void {
    this.frames.push(frame);
  }
}

function frameKind(frame: string): unknown {
  const value: unknown = JSON.parse(frame);
  return typeof value === 'object' && value !== null && 'kind' in value ? value.kind : undefined;
}

describe('BridgeClient reliability ownership', () => {
  it('cancels and releases 1,000 superseded requests without retaining promises', async () => {
    const sender = new RecordingSender();
    const client = new BridgeClient(sender);
    const results: Promise<unknown>[] = [];

    for (let index = 0; index < 1_000; index += 1) {
      const request = client.requestCancellable('ls/textDocument/completion', { index });
      results.push(request.result.catch((error: unknown) => error));
      request.cancel();
    }

    const errors = await Promise.all(results);
    expect(errors.every((error) => error instanceof BridgeCancelledError)).toBe(true);
    expect(client.debugSnapshot()).toEqual({
      connected: true,
      pendingRequests: 0,
      eventListeners: 0,
    });
    expect(sender.frames.filter((frame) => frameKind(frame) === 'cancel')).toHaveLength(1_000);
  });

  it('times out at the owning request, sends cancellation, and drops a late response', async () => {
    vi.useFakeTimers();
    try {
      const sender = new RecordingSender();
      const client = new BridgeClient(sender);
      const request = client.requestCancellable('trace/eval', {}, { timeoutMs: 25 });
      const rejected = request.result.catch((error: unknown) => error);

      await vi.advanceTimersByTimeAsync(25);
      await expect(rejected).resolves.toBeInstanceOf(BridgeTimeoutError);
      expect(client.debugSnapshot().pendingRequests).toBe(0);

      client.receive(JSON.stringify({
        kind: 'response',
        id: request.id,
        outcome: { status: 'ok', result: { stale: true } },
      }));
      expect(client.debugSnapshot().pendingRequests).toBe(0);
      expect(frameKind(sender.frames.at(-1) ?? '{}')).toBe('cancel');
    } finally {
      vi.useRealTimers();
    }
  });

  it('rejects every pending request and clears listeners on transport disconnect', async () => {
    const sender = new RecordingSender();
    const client = new BridgeClient(sender);
    const stop = client.onEvent(() => undefined);
    const first = client.request('project/open', {}).catch((error: unknown) => error);
    const second = client.request('build/run', {}).catch((error: unknown) => error);

    client.disconnect('test transport closed');

    await expect(first).resolves.toBeInstanceOf(BridgeDisconnectedError);
    await expect(second).resolves.toBeInstanceOf(BridgeDisconnectedError);
    expect(client.debugSnapshot()).toEqual({
      connected: false,
      pendingRequests: 0,
      eventListeners: 0,
    });
    stop();
    await expect(client.request('project/recent', {})).rejects.toBeInstanceOf(BridgeDisconnectedError);
  });

  it('rejects a synchronous sender failure without retaining the request', async () => {
    const client = new BridgeClient({
      send() {
        throw new Error('transport unavailable');
      },
    });

    await expect(client.request('project/open', {})).rejects.toThrow('transport unavailable');
    expect(client.debugSnapshot().pendingRequests).toBe(0);
  });
});
