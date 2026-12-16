// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Covers the one thing `createLilyBridgeMessageTransport` does that a bare `client.request()`
 * passthrough could not: a `$/cancelRequest` notification for a still-pending request reaches
 * that exact request's own `BridgeClient.requestCancellable` `cancel()` closure, instead of being
 * forwarded as a doomed `ls/$/cancelRequest` bridge call nothing handles.
 */

import { describe, expect, it, vi } from 'vitest';
import type { NotificationMessage, RequestMessage } from 'vscode-jsonrpc/browser';
import type { BridgeClient } from '@lilyforge/lilybridge-client';
import { createLilyBridgeMessageTransport } from './LilyBridgeMessageTransport.js';

function requestMessage(id: number, method: string): RequestMessage {
  return { jsonrpc: '2.0', id, method, params: {} };
}

function cancelNotification(id: number): NotificationMessage {
  return { jsonrpc: '2.0', method: '$/cancelRequest', params: { id } };
}

/** A `BridgeClient` stand-in whose `requestCancellable` never settles on its own — the test
 * settles or cancels it explicitly, the same way a real in-flight `ls/textDocument/inlayHint`
 * call would still be open when Monaco supersedes it. */
function fakeClient(): {
  client: BridgeClient;
  requestCancellable: ReturnType<typeof vi.fn>;
  request: ReturnType<typeof vi.fn>;
  settle: (value: unknown) => void;
  cancel: ReturnType<typeof vi.fn>;
} {
  let resolve: ((value: unknown) => void) | undefined;
  const cancel = vi.fn();
  const requestCancellable = vi.fn(() => ({
    id: 1,
    result: new Promise((r) => {
      resolve = r;
    }),
    cancel,
  }));
  const request = vi.fn(() => Promise.resolve(null));
  const client = {
    requestCancellable,
    request,
    onEvent: () => () => undefined,
  } as unknown as BridgeClient;
  return {
    client,
    requestCancellable,
    request,
    settle: (value: unknown) => resolve?.(value),
    cancel,
  };
}

describe('the LilyBridge message transport', () => {
  it('cancels the matching in-flight request instead of forwarding $/cancelRequest', async () => {
    const { client, cancel, request } = fakeClient();
    const { writer } = createLilyBridgeMessageTransport(client);

    void writer.write(requestMessage(7, 'textDocument/inlayHint'));
    await writer.write(cancelNotification(7));

    expect(cancel).toHaveBeenCalledOnce();
    // Never forwarded as an `ls/$/cancelRequest` bridge request — nothing on the other end
    // handles that method name.
    expect(request).not.toHaveBeenCalled();
  });

  it('does nothing for a request id no longer in flight', async () => {
    const { client, cancel } = fakeClient();
    const { writer } = createLilyBridgeMessageTransport(client);

    await expect(writer.write(cancelNotification(404))).resolves.toBeUndefined();
    expect(cancel).not.toHaveBeenCalled();
  });

  it('forwards every other notification as a bridge request, as before', () => {
    const { client, request } = fakeClient();
    const { writer } = createLilyBridgeMessageTransport(client);

    const didChange: NotificationMessage = {
      jsonrpc: '2.0',
      method: 'textDocument/didChange',
      params: { fake: true },
    };
    void writer.write(didChange);

    expect(request).toHaveBeenCalledWith('ls/textDocument/didChange', { fake: true });
  });

  it('clears a request out of the cancel map once it settles, on its own', async () => {
    const { client, cancel, settle } = fakeClient();
    const { writer } = createLilyBridgeMessageTransport(client);

    const pending = writer.write(requestMessage(3, 'textDocument/inlayHint'));
    settle([]);
    await pending;

    await writer.write(cancelNotification(3));
    expect(cancel).not.toHaveBeenCalled();
  });
});
