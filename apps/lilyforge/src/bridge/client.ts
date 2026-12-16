// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one module permitted to call into Tauri's IPC layer (`docs/CONVENTIONS.md` §2: "All
 * backend communication goes through the generated `lilybridge` client. Direct `invoke()` calls
 * are forbidden outside the generated transport layer") — enforced by `eslint.config.js`'s
 * `no-restricted-imports` rule everywhere else in `src/`.
 *
 * `@lilyforge/lilybridge-client`'s {@link BridgeClient} is transport-agnostic: it wants a
 * {@link Sender} — anything that can accept one already-encoded frame — and feeds it decoded
 * frames back through `receive()`. `apps/lilyforge/src-tauri/src/commands.rs`'s two commands are
 * request/response IPC calls, not a raw byte stream the way stdio and WebSocket are, so
 * {@link TauriSender} below adapts one shape to the other: every `send()` is one `invoke()` call
 * whose resolved value is fed straight back into `receive()`, and every `lilybridge://event`
 * Tauri event is fed back the same way.
 */

import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { BridgeClient, type Sender } from '@lilyforge/lilybridge-client';
import { log } from '../log.js';

const TAURI_EVENT_NAME = 'lilybridge://event';

class TauriSender implements Sender {
  // Assigned immediately after construction (`createBridgeClient` below) — `BridgeClient` itself
  // is what this sender feeds `receive()` calls back into, so the two must be constructed
  // together and neither can exist without the other.
  client!: BridgeClient;

  send(frame: string): void {
    const message = JSON.parse(frame) as { kind: string; id?: number };

    if (message.kind === 'request') {
      const { kind: _kind, ...request } = message as { kind: string } & Record<string, unknown>;
      invoke('dispatch_request', { request })
        .then((response) => {
          this.client.receive(JSON.stringify({ kind: 'response', ...(response as object) }));
        })
        .catch((error: unknown) => {
          // `dispatch_request`'s own `Result` never carries an `Err` (the uniform error model
          // lives inside the `Response` payload above); a rejection here means the IPC call
          // itself never reached that far — an ACL refusal, a serialisation failure. Synthesising
          // a `BridgeError` response through the same `receive()` path means every caller of
          // `BridgeClient.request()` handles both failure shapes identically, rather than some
          // call sites needing to catch a raw IPC rejection nobody else has to.
          this.client.receive(
            JSON.stringify({
              kind: 'response',
              id: message.id,
              outcome: {
                status: 'error',
                error: { code: 'internal', message: String(error) },
              },
            }),
          );
        });
      return;
    }

    if (message.kind === 'cancel') {
      const { kind: _kind, ...cancel } = message as { kind: string } & Record<string, unknown>;
      // Fire-and-forget by the wire protocol's own design (`docs/BRIDGE-PROTOCOL.md` §1: "no
      // reply expected either way"); a failed IPC call still must not become an unhandled
      // rejection.
      invoke('cancel_request', { cancel }).catch((error: unknown) => {
        log.warn('bridge', 'cancel_request failed', error);
      });
    }
  }
}

/** One live connection to the Tauri backend, and its event-forwarding subscription. Call
 * {@link teardown} once, on application shutdown, to stop forwarding events. */
export interface Bridge {
  client: BridgeClient;
  teardown: () => void;
}

/** Create the one {@link BridgeClient} this application uses, wired to real Tauri IPC. */
export function createBridgeClient(): Bridge {
  const sender = new TauriSender();
  const client = new BridgeClient(sender);
  sender.client = client;

  let unlisten: (() => void) | undefined;
  const disconnect = (): void => {
    client.disconnect('Tauri webview transport closed');
  };
  window.addEventListener('pagehide', disconnect, { once: true });
  listen<{ topic: string; payload: unknown; sequence: number }>(TAURI_EVENT_NAME, (event) => {
    client.receive(JSON.stringify({ kind: 'event', ...event.payload }));
  })
    .then((stop) => {
      unlisten = stop;
    })
    .catch((error: unknown) => {
      // Not fatal to the running session: the request/response half of the bridge (`send()`
      // above) works independently of the event subscription, so a shell that cannot subscribe
      // to events still functions for everything this work needs — see this module's own
      // `Failure is data, not an error response` precedent in `crates/lilybridge/src/handlers.rs`.
      log.warn('bridge', 'could not subscribe to backend events', error);
    });

  return {
    client,
    teardown: () => {
      unlisten?.();
      // React StrictMode invokes effect cleanup/reconnect once in development while the webview
      // itself remains alive. The actual transport lifetime ends at `pagehide`, above.
    },
  };
}

export type {
  BridgeClient,
  BridgeRequestError,
  BridgeCancelledError,
  BridgeTimeoutError,
  BridgeDisconnectedError,
} from '@lilyforge/lilybridge-client';
