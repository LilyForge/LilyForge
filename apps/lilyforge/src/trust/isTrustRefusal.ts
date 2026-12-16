// SPDX-License-Identifier: GPL-3.0-or-later

import { BridgeRequestError } from '@lilyforge/lilybridge-client';

/**
 * Whether `error` is specifically the "this project is not trusted yet" refusal every trust-gated
 * bridge method reports identically (`crates/lilybridge/src/handlers.rs::handle_build_run`/
 * `handle_trace_eval`, both refusing with `BridgeError::invalid_request` and a message containing
 * `trust: true`). Matched on message content, not a dedicated error code: `BridgeErrorCode` has no
 * `TrustRefused` variant (only the generic `invalid-request`), and adding one is a larger,
 * version-negotiation-relevant change this work does not make — see
 * `docs/BRIDGE-PROTOCOL.md` §3's own note on why the two backend handlers share this exact wording.
 */
export function isTrustRefusal(error: unknown): boolean {
  return (
    error instanceof BridgeRequestError &&
    error.code === 'invalid-request' &&
    error.message.includes('trust: true')
  );
}
