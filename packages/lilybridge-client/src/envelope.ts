// SPDX-License-Identifier: MIT OR Apache-2.0

/**
 * Hand-written, not generated: the envelope's shape is generic over its payload
 * (`Request<P>`, `Response<R>`, `Event<P>`), which JSON Schema — and therefore
 * `json-schema-to-typescript` — has no way to describe. `crates/lilybridge/schemas/envelope.json`
 * covers the one piece of the envelope that *isn't* generic, {@link BridgeError}; every shape here
 * matches `crates/lilybridge/src/envelope.rs` and `crates/lilybridge/src/transport/mod.rs`
 * field-for-field, including their `#[serde(rename_all = "kebab-case")]` wire spelling. A change to
 * either file's shape must be mirrored here by hand — there is no drift check for this file, unlike
 * `src/generated/*.ts`, precisely because it cannot be generated.
 */

export type { BridgeError, BridgeErrorCode } from './generated/envelope.js';
import type { BridgeError } from './generated/envelope.js';

/** Mirrors `lilybridge::envelope::ProtocolVersion`. */
export interface ProtocolVersion {
  major: number;
  minor: number;
}

/** The protocol version this client speaks. Bump alongside `ProtocolVersion::CURRENT`. */
export const PROTOCOL_VERSION: ProtocolVersion = { major: 1, minor: 0 };

/** Mirrors `lilybridge::envelope::Outcome<R>`. */
export type Outcome<R> =
  | { status: 'ok'; result: R }
  | { status: 'error'; error: BridgeError };

/** Mirrors `lilybridge::envelope::Request<P>`. */
export interface Request<P> {
  id: number;
  method: string;
  params: P;
  'protocol-version': ProtocolVersion;
}

/** Mirrors `lilybridge::envelope::Response<R>`. */
export interface Response<R> {
  id: number;
  outcome: Outcome<R>;
}

/** Mirrors `lilybridge::envelope::Event<P>`. */
export interface Event<P> {
  topic: string;
  payload: P;
  sequence: number;
}

/** Mirrors `lilybridge::envelope::CancelRequest`. */
export interface CancelRequest {
  id: number;
}

/**
 * Mirrors `lilybridge::transport::WireMessage`: the one shape that crosses any transport, tagged
 * by `kind` and merged with its own fields (`#[serde(tag = "kind")]` on a struct-shaped variant
 * serialises flat, not nested under a second key).
 */
export type WireMessage<P = unknown, R = unknown> =
  | ({ kind: 'request' } & Request<P>)
  | ({ kind: 'response' } & Response<R>)
  | ({ kind: 'event' } & Event<P>)
  | ({ kind: 'cancel' } & CancelRequest);

let nextCorrelationId = 1;

/** The next client-generated correlation id, mirroring `CorrelationId::next`'s counter. */
export function nextRequestId(): number {
  const id = nextCorrelationId;
  nextCorrelationId += 1;
  return id;
}

/** Build a {@link Request}, filling in the id and the protocol version. */
export function makeRequest<P>(method: string, params: P): Request<P> {
  return {
    id: nextRequestId(),
    method,
    params,
    'protocol-version': PROTOCOL_VERSION,
  };
}
