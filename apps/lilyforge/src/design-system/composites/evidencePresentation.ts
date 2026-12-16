// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The one semantic vocabulary every
 * evidence-bearing surface (Property Viewer, explanations, collisions/spacing, Override
 * Generator) renders through, so an unresolved/partial/proposed result can never be styled to
 * look more certain than the backend actually knows it to be (the UI must
 * make the same distinction `grobtrace` guarantees in its data model).
 *
 * Every function here is an **adapter**, not a domain type: it maps an existing, already-typed
 * backend DTO variant to one of these seven presentation roles. It never changes what the backend
 * meant, and it never invents a new backend state — see this module's own exhaustive `switch`es,
 * each ending in a `never` check so a new DTO variant fails the build loudly instead of silently
 * inheriting the wrong colour.
 */

import type { traceProvenanceResult, traceVerifyResult } from '@lilyforge/lilybridge-client';

export type EvidencePresentation =
  | 'observed'
  | 'inferred'
  | 'unresolved'
  | 'proposed'
  | 'verified'
  | 'warning'
  | 'error';

/**
 * Every `AnalysisCompletenessDto`-shaped type (collisions/spacing/explain/eval/break-analysis/
 * diff/breakpoints results) and `ProvenanceChainDto.completeness` share this same four-`kind`
 * discriminant, even though `crates/lilybridge/src/dto/trace.rs` keeps them as separate Rust
 * types on purpose (each domain's `partial` arm carries different extra fields — `gaps` here,
 * `reason` there). This adapter only ever reads `kind`, so one function safely serves both
 * without merging what the backend keeps distinct.
 */
export interface CompletenessLike {
  kind: 'complete' | 'partial' | 'unsupported' | 'unavailable';
}

export function analysisCompletenessToEvidence(completeness: CompletenessLike): EvidencePresentation {
  switch (completeness.kind) {
    case 'complete':
      return 'observed';
    case 'partial':
    case 'unsupported':
    case 'unavailable':
      return 'unresolved';
    default:
      return completeness.kind satisfies never;
  }
}

/**
 * `crates/grobtrace/src/provenance/chain.rs`'s own doc comment on `ContributionDisposition::
 * Applied`: "This contribution is the chain's winner" — disposition alone already encodes
 * whether a contribution won, so this adapter needs no separate `chain.winner` index lookup.
 * `Unresolved` is `grobtrace`'s explicit "available data cannot place this candidate — never
 * silently promoted to a winner"; every other variant is a contribution that was considered and
 * did not take effect (superseded/reverted/expired/out-of-scope/wrong-context/different-target/
 * observed-but-non-causal) — evidence the analysis looked at, not the answer.
 */
export function dispositionToEvidence(
  disposition: traceProvenanceResult.ContributionDispositionDto,
): EvidencePresentation {
  switch (disposition) {
    case 'applied':
      return 'observed';
    case 'unresolved':
      return 'unresolved';
    case 'superseded':
    case 'reverted':
    case 'expired':
    case 'out-of-scope':
    case 'wrong-context':
    case 'different-target':
    case 'observed-but-non-causal':
      return 'inferred';
    default:
      return disposition satisfies never;
  }
}

/**
 * `VerificationStateDto`'s `not-run` arm is deliberately excluded from this adapter's input type:
 * a proposal that has never been verified renders as the Override Generator's own `proposed`
 * empty-state text (empty states name why the surface is empty), not a chip next
 * to a verification outcome that does not exist yet.
 */
export function verificationStateToEvidence(
  state: Exclude<traceVerifyResult.VerificationStateDto['kind'], 'not-run'>,
): EvidencePresentation {
  switch (state) {
    case 'passed':
      return 'verified';
    case 'failed':
      return 'error';
    case 'inconclusive':
    case 'unavailable':
      return 'unresolved';
    default:
      return state satisfies never;
  }
}
