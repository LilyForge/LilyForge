// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The custom LSP message transport: adapts
 * `vscode-jsonrpc`'s reader/writer duplex — the extension point a real LSP client plugs a
 * transport into — onto `BridgeClient`'s request/response-with-events shape, so nothing here
 * hand-rolls JSON-RPC framing or correlation (`vscode-jsonrpc` still does both).
 *
 * The two shapes do not line up for free: `vscode-jsonrpc` expects to *write* an outgoing request
 * and later *read* its response as two independent events on a duplex stream, matched by id.
 * `BridgeClient.requestCancellable()` returns a single `Promise` that already does that matching
 * internally, plus a `cancel()` closure over the same in-flight request. The writer below bridges
 * the gap: writing a request message calls `client.requestCancellable()`, keeping `cancel` around
 * by `vscode-jsonrpc`'s own request id; the settled promise is turned back into a synthetic
 * response message delivered to the reader — as if it had arrived on the wire, which, one layer
 * down, it did. A `$/cancelRequest` notification for that same id — `vscode-jsonrpc`'s own
 * response to a `CancellationToken` firing on the request that produced it — is intercepted
 * rather than forwarded, and calls that stored `cancel` directly: without it, a superseded
 * `provideInlayHints` fetch (Monaco re-fetches on nearly every edit, scroll, and cursor move) ran
 * to completion on the server regardless, piling up behind everything else on `lilyls`'s single
 * request lock — including, empirically, a save's own `formatting` request.
 *
 * Position encoding: this client is always UTF-16 (`docs/POSITION-ENCODING.md` §3 — Monaco's own
 * model indexes in UTF-16 code units, matching LSP's mandatory default), so nothing here
 * negotiates or converts anything; `ls/initialize`'s own negotiation (`crates/lilyls`) always
 * lands on that default for this one client, and this transport just carries positions through
 * unchanged.
 */

import {
  AbstractMessageReader,
  AbstractMessageWriter,
  Message,
  type DataCallback,
  type Disposable,
  type MessageReader,
  type MessageWriter,
  type NotificationMessage,
  type RequestMessage,
  type ResponseMessage,
} from 'vscode-jsonrpc/browser';
import { BridgeRequestError, type BridgeClient } from '@lilyforge/lilybridge-client';
import { log } from '../../log.js';

/** Every `ls/*` method this transport carries is dispatched under this prefix
 * (`crates/lilybridge/src/handlers.rs`'s sibling `ls_domain`) — bare LSP method names
 * (`textDocument/hover`) are never sent as-is. */
const LS_METHOD_PREFIX = 'ls/';

/** The LSP spec's own fixed notification method for cancelling an in-flight request
 * (`vscode-jsonrpc`'s `CancelNotification.type`, not itself exported) — `#writeNotification`
 * below intercepts exactly this method name rather than forwarding it like every other
 * notification, since `ls/$/cancelRequest` has no handler on the other end and, unlike every
 * other notification this transport carries, its payload names a *different*, earlier request by
 * `vscode-jsonrpc`'s own id, not `lilybridge`'s. */
const CANCEL_REQUEST_METHOD = '$/cancelRequest';

class LilyBridgeMessageReader extends AbstractMessageReader implements MessageReader {
  #callback: DataCallback | undefined;

  listen(callback: DataCallback): Disposable {
    this.#callback = callback;
    return { dispose: () => (this.#callback = undefined) };
  }

  /** Deliver a message that "arrived": a response the writer synthesised, or a server-pushed
   * notification forwarded from a `lilybridge` event (`ls/textDocument/publishDiagnostics`). */
  deliver(message: Message): void {
    this.#callback?.(message);
  }
}

class LilyBridgeMessageWriter extends AbstractMessageWriter implements MessageWriter {
  /** One entry per in-flight request, keyed by `vscode-jsonrpc`'s own request id — exactly
   * `BridgeClient.requestCancellable`'s `cancel` closure, so a `$/cancelRequest` notification
   * (Monaco superseding a stale `provideInlayHints` fetch, most often) reaches the *same*
   * `lilybridge` correlation id `#writeRequest` opened, instead of the plain `client.request`
   * this replaced, which gave a caller no way to ever cancel what it started. */
  readonly #cancels = new Map<RequestMessage['id'], () => void>();

  constructor(
    private readonly client: BridgeClient,
    private readonly reader: LilyBridgeMessageReader,
  ) {
    super();
  }

  async write(message: Message): Promise<void> {
    if (Message.isRequest(message)) {
      await this.#writeRequest(message);
      return;
    }
    if (Message.isNotification(message)) {
      this.#writeNotification(message);
    }
  }

  async #writeRequest(request: RequestMessage): Promise<void> {
    const { result, cancel } = this.client.requestCancellable(
      LS_METHOD_PREFIX + request.method,
      request.params,
    );
    this.#cancels.set(request.id, cancel);
    try {
      const value = await result;
      const response: ResponseMessage = { jsonrpc: '2.0', id: request.id, result: value ?? null };
      this.reader.deliver(response);
    } catch (error) {
      const response: ResponseMessage = {
        jsonrpc: '2.0',
        id: request.id,
        error: {
          // `BridgeError`'s own string codes (`invalid-request`, `internal`, …) don't map 1:1
          // onto LSP's numeric JSON-RPC codes, and nothing on this side needs finer granularity
          // than "the request failed" — `error.message` below carries the real reason.
          code: -32603,
          message: error instanceof BridgeRequestError ? error.message : String(error),
        },
      };
      this.reader.deliver(response);
    } finally {
      this.#cancels.delete(request.id);
    }
  }

  #writeNotification(notification: NotificationMessage): void {
    if (notification.method === CANCEL_REQUEST_METHOD) {
      const target = (notification.params as { id?: RequestMessage['id'] } | undefined)?.id;
      if (target !== undefined) {
        this.#cancels.get(target)?.();
      }
      return;
    }
    // Fire-and-forget both ways, matching real LSP notification semantics: the sender never
    // learns whether a notification was applied, on the wire or here.
    this.client.request(LS_METHOD_PREFIX + notification.method, notification.params).catch((error: unknown) => {
      log.warn('ls-transport', `notification ${notification.method} failed`, error);
    });
  }

  end(): void {
    // Nothing to close: `BridgeClient` owns the underlying Tauri IPC connection's lifetime, not
    // this transport.
  }
}

export interface LilyBridgeMessageTransport {
  reader: MessageReader;
  writer: MessageWriter;
  dispose: () => void;
}

/** Build the transport `createMessageConnection` (`vscode-jsonrpc/browser`) needs, wired to
 * `client`. Every `ls/*` event `client` receives is forwarded to the reader as a server-pushed
 * notification — today, only `ls/textDocument/publishDiagnostics`, but nothing here special-cases
 * that topic by name. */
export function createLilyBridgeMessageTransport(client: BridgeClient): LilyBridgeMessageTransport {
  const reader = new LilyBridgeMessageReader();
  const writer = new LilyBridgeMessageWriter(client, reader);

  const unsubscribe = client.onEvent((event) => {
    if (!event.topic.startsWith(LS_METHOD_PREFIX)) {
      return;
    }
    const notification: NotificationMessage = {
      jsonrpc: '2.0',
      method: event.topic.slice(LS_METHOD_PREFIX.length),
      params: event.payload as NotificationMessage['params'],
    };
    reader.deliver(notification);
  });

  return { reader, writer, dispose: unsubscribe };
}
