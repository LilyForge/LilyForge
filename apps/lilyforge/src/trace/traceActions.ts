// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The `trace` bridge requests: thin
 * projections, no logic beyond parameter passing — matching `grob/grobActions.ts`'s own established
 * discipline for the sibling `grob`/`geometry` domains.
 */

import type {
  tracePropose,
  traceProposeResult,
  traceProvenance,
  traceProvenanceResult,
  traceVerify,
  traceVerifyResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

/** `trace/provenance` — a property's full provenance chain, `null` for the documented, ordinary
 * "no instrumented data, or this grob/property has no chain" case, never thrown as an error.
 *
 * `withTrace` (default `false`) is the explicit, user-initiated "Get trace evidence" action: it
 * asks the backend to run a fresh, narrowly-filtered instrumented rebuild
 * (`crate::handlers::collect_trace_for_property`) before building the chain, so trace-dependent
 * contributions stop reporting `Unavailable`. It is a real rebuild — seconds, not the plain
 * fetch's own <150ms budget — which is why it is never the default. */
export async function fetchProvenance(
  client: BridgeClient,
  build: string,
  source: string,
  grob: traceProvenance.GrobIdDto,
  propertyPath: readonly string[],
  options?: { withTrace?: boolean; entry?: string; profile?: string },
): Promise<traceProvenanceResult.ProvenanceChainDto | null> {
  const result = await client.request<
    traceProvenance.ProvenanceParamsDto,
    traceProvenanceResult.ProvenanceResultDto
  >('trace/provenance', {
    build,
    source,
    grob,
    'property-path': [...propertyPath],
    'with-trace': options?.withTrace,
    entry: options?.entry,
    profile: options?.profile,
  });
  return result.chain ?? null;
}

/** `trace/propose` — `null` when the backend refused
 * the request (an unsafe insertion context, a stale source revision) or has no instrumented data
 * for `build`, never thrown as an error. */
export async function proposeOverride(
  client: BridgeClient,
  build: string,
  source: string,
  request: tracePropose.OverrideRequestDto,
): Promise<traceProposeResult.OverrideProposalDto | null> {
  const result = await client.request<
    tracePropose.ProposeParamsDto,
    traceProposeResult.ProposeResultDto
  >('trace/propose', { build, source, request });
  return result.proposal ?? null;
}

/** `trace/verify` — re-proposes and recompiles in an overlay; `null` under the same
 * conditions `proposeOverride` returns `null` for. */
export async function verifyOverride(
  client: BridgeClient,
  build: string,
  source: string,
  request: traceVerify.OverrideRequestDto,
  entry?: string,
  profile?: string,
): Promise<traceVerifyResult.OverrideProposalDto | null> {
  const result = await client.request<
    traceVerify.VerifyParamsDto,
    traceVerifyResult.VerifyResultDto
  >('trace/verify', { build, source, request, entry, profile });
  return result.proposal ?? null;
}
