// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * The generated client (`docs/CONVENTIONS.md` §2: "All backend communication goes through the
 * generated `lilybridge` client. Direct `invoke()` calls are forbidden outside the generated
 * transport layer"). This module *is* that transport layer — `apps/lilyforge` is
 * the first consumer bound by the rule, not the one that writes it.
 *
 * Deliberately agnostic over which wire transport carries the bytes: a {@link Sender} is anything
 * that can accept one already-encoded frame, so the same {@link BridgeClient} drives a WebSocket,
 * a Tauri IPC channel, or a stdio child process — whichever `crates/lilybridge/src/transport`
 * adapter is on the other end. The caller owns the actual socket/channel and feeds incoming frames
 * to {@link BridgeClient.receive}.
 */

import type { BridgeError } from './generated/envelope.js';
import {
  makeRequest,
  nextRequestId,
  type CancelRequest,
  type Event,
  type WireMessage,
} from './envelope.js';

/** Anything that can send one already-encoded frame. */
export interface Sender {
  send(frame: string): void;
}

/** Thrown when a request's {@link import('./envelope.js').Outcome} is `error`. */
export class BridgeRequestError extends Error {
  readonly code: BridgeError['code'];
  readonly domain: BridgeError['domain'];

  constructor(error: BridgeError) {
    super(error.message);
    this.name = 'BridgeRequestError';
    this.code = error.code;
    this.domain = error.domain;
  }
}

/** Rejection used when the caller cancels work before a bridge response arrives. */
export class BridgeCancelledError extends Error {
  constructor() {
    super('bridge request cancelled');
    this.name = 'BridgeCancelledError';
  }
}

/** Rejection used when a request exceeds its explicitly configured local deadline. */
export class BridgeTimeoutError extends Error {
  readonly timeoutMs: number;

  constructor(timeoutMs: number) {
    super(`bridge request timed out after ${timeoutMs} ms`);
    this.name = 'BridgeTimeoutError';
    this.timeoutMs = timeoutMs;
  }
}

/** Rejection used when the owning transport disconnects with work still pending. */
export class BridgeDisconnectedError extends Error {
  constructor(reason = 'bridge transport disconnected') {
    super(reason);
    this.name = 'BridgeDisconnectedError';
  }
}

/** Optional local request controls. The wire protocol remains unchanged. */
export interface BridgeRequestOptions {
  timeoutMs?: number;
}

/** Developer/test counters used by deterministic leak assertions. */
export interface BridgeClientSnapshot {
  connected: boolean;
  pendingRequests: number;
  eventListeners: number;
}

type EventListener = (event: Event<unknown>) => void;

/**
 * A live connection to a `lilybridge` server: request/response with correlation, cancellation,
 * and event subscription — the one thing every frontend component needs, so no component reaches
 * for a raw `send()`/`onmessage` pair of its own.
 */
export class BridgeClient {
  readonly #sender: Sender;
  readonly #pending = new Map<number, {
    resolve: (value: unknown) => void;
    reject: (error: unknown) => void;
    timer?: ReturnType<typeof setTimeout>;
  }>();
  readonly #listeners = new Set<EventListener>();
  #connected = true;

  constructor(sender: Sender) {
    this.#sender = sender;
  }

  /**
   * Call `method` with `params`, resolving with the typed result or rejecting with a
   * {@link BridgeRequestError}.
   */
  request<P, R>(method: string, params: P, options?: BridgeRequestOptions): Promise<R> {
    return this.requestCancellable<P, R>(method, params, options).result;
  }

  /**
   * Like {@link request}, but also returns the correlation id and a `cancel()` closure over it —
   * for a caller that needs to offer the user a visible cancel action for *this specific* request
   * (the debugger's Scheme console: "a visible cancel action ... wired
   * to the existing cancellation ... guarantees `grobtrace::eval` already provides"), rather than
   * `cancel(id)`'s bare id with no way for an ordinary `request()` caller to have learned it.
   * `cancel()` is exactly {@link cancel} closed over this request's own id — fire-and-forget, like
   * the wire protocol itself; it does nothing once the request has already settled.
   */
  requestCancellable<P, R>(
    method: string,
    params: P,
    options?: BridgeRequestOptions,
  ): { id: number; result: Promise<R>; cancel: () => void } {
    const request = makeRequest(method, params);
    const message: WireMessage<P, R> = { kind: 'request', ...request };

    const result = new Promise<R>((resolve, reject) => {
      if (!this.#connected) {
        reject(new BridgeDisconnectedError());
        return;
      }
      const timeoutMs = options?.timeoutMs;
      if (timeoutMs !== undefined && (!Number.isFinite(timeoutMs) || timeoutMs <= 0)) {
        reject(new RangeError('bridge timeout must be finite and greater than zero'));
        return;
      }
      const pending: {
        resolve: (value: unknown) => void;
        reject: (error: unknown) => void;
        timer?: ReturnType<typeof setTimeout>;
      } = {
        resolve: resolve as (value: unknown) => void,
        reject,
      };
      if (timeoutMs !== undefined) {
        pending.timer = setTimeout(() => {
          if (!this.#pending.delete(request.id)) {
            return;
          }
          this.#sendCancel(request.id);
          reject(new BridgeTimeoutError(timeoutMs));
        }, timeoutMs);
      }
      this.#pending.set(request.id, pending);
      try {
        this.#sender.send(JSON.stringify(message));
      } catch (error) {
        this.#settle(request.id);
        reject(error);
      }
    });

    return { id: request.id, result, cancel: () => { this.cancel(request.id); } };
  }

  /** Ask the server to cancel an in-flight request. Fire-and-forget, like the wire protocol itself. */
  cancel(id: number): void {
    const pending = this.#pending.get(id);
    if (!pending) {
      return;
    }
    this.#settle(id);
    this.#sendCancel(id);
    pending.reject(new BridgeCancelledError());
  }

  /** Reject all work and listeners owned by a transport that is going away. Idempotent. */
  disconnect(reason?: string): void {
    if (!this.#connected) {
      return;
    }
    this.#connected = false;
    const error = new BridgeDisconnectedError(reason);
    for (const [id, pending] of this.#pending) {
      this.#settle(id);
      pending.reject(error);
    }
    this.#listeners.clear();
  }

  /** Current ownership counts for local profiling and soak assertions. */
  debugSnapshot(): BridgeClientSnapshot {
    return {
      connected: this.#connected,
      pendingRequests: this.#pending.size,
      eventListeners: this.#listeners.size,
    };
  }

  /** Register a listener for every event this connection receives, regardless of topic. */
  onEvent(listener: EventListener): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  /**
   * Feed one incoming, already-decoded frame to this client — call this from the transport's own
   * `onmessage`/event-listener callback.
   */
  receive(frame: string): void {
    let message: WireMessage;
    try {
      message = JSON.parse(frame) as WireMessage;
    } catch {
      return; // A malformed frame from the server is a server-side bug; nothing to do client-side.
    }

    switch (message.kind) {
      case 'response': {
        const pending = this.#pending.get(message.id);
        if (!pending) {
          return; // A stale reply after a reconnect: data a client can detect and drop.
        }
        this.#settle(message.id);
        if (message.outcome.status === 'ok') {
          pending.resolve(message.outcome.result);
        } else {
          pending.reject(new BridgeRequestError(message.outcome.error));
        }
        return;
      }
      case 'event': {
        const event: Event<unknown> = {
          topic: message.topic,
          payload: message.payload,
          sequence: message.sequence,
        };
        for (const listener of this.#listeners) {
          listener(event);
        }
        return;
      }
      case 'request':
      case 'cancel':
        // This client never receives these; a server that sends one is not speaking this
        // protocol's client role correctly. Dropped, not thrown: one malformed peer message must
        // not take down an otherwise-healthy connection.
        return;
      default: {
        const exhaustive: never = message;
        void exhaustive;
      }
    }
  }

  #settle(id: number): void {
    const pending = this.#pending.get(id);
    if (pending?.timer !== undefined) {
      clearTimeout(pending.timer);
    }
    this.#pending.delete(id);
  }

  #sendCancel(id: number): void {
    const cancel: CancelRequest = { id };
    const message: WireMessage = { kind: 'cancel', ...cancel };
    try {
      this.#sender.send(JSON.stringify(message));
    } catch {
      // The local request is already settled. A transport failure while sending best-effort
      // cancellation cannot make it pending again.
    }
  }
}

export { nextRequestId };
