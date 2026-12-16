// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The remaining `trace` bridge requests — collision,
 * spacing/break, geometric diff, explanation, Scheme evaluation, callback breakpoints, and the
 * Scheme console's isolation statement. Thin projections only, matching `traceActions.ts`'s own
 * established discipline for the sibling provenance/override methods — no logic beyond parameter
 * passing and unwrapping the response's own optional field.
 */

import type {
  traceCollisions,
  traceCollisionsResult,
  traceSpacing,
  traceSpacingResult,
  traceBreakAnalysis,
  traceBreakAnalysisResult,
  traceDiff,
  traceDiffResult,
  traceExplain,
  traceExplainResult,
  traceEval,
  traceEvalResult,
  traceBreakpoints,
  traceBreakpointsResult,
  tracePlatformCapabilityResult,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';

/** `trace/collisions` — every finding, in the backend's own deterministic order. */
export async function queryCollisions(
  client: BridgeClient,
  build: string,
  options?: {
    page?: number;
    proximityThreshold?: number;
    severityThresholds?: traceCollisions.SeverityThresholdsDto;
    axis?: traceCollisions.SweepAxisDto;
  },
): Promise<traceCollisionsResult.CollisionDto[]> {
  const result = await client.request<
    traceCollisions.CollisionsParamsDto,
    traceCollisionsResult.CollisionsResultDto
  >('trace/collisions', {
    build,
    page: options?.page,
    'proximity-threshold': options?.proximityThreshold,
    'severity-thresholds': options?.severityThresholds,
    axis: options?.axis,
  });
  return result.collisions;
}

/** `trace/spacing` — `null` when `build` names no indexed build. */
export async function querySpacing(
  client: BridgeClient,
  build: string,
  system?: number,
): Promise<traceSpacingResult.SpacingAnalysisDto | null> {
  const result = await client.request<
    traceSpacing.SpacingParamsDto,
    traceSpacingResult.SpacingResultDto
  >('trace/spacing', { build, system });
  return result.analysis ?? null;
}

/** `trace/break-analysis` — `null` when `build` names no indexed build. */
export async function queryBreakAnalysis(
  client: BridgeClient,
  build: string,
  scope: traceBreakAnalysis.BreakScopeDto,
): Promise<traceBreakAnalysisResult.BreakAnalysisDto | null> {
  const result = await client.request<
    traceBreakAnalysis.BreakAnalysisParamsDto,
    traceBreakAnalysisResult.BreakAnalysisResultDto
  >('trace/break-analysis', { build, scope });
  return result.analysis ?? null;
}

/** `trace/diff` (the before/after comparison mode) — `null` when either build names no indexed
 * build. A genuine refusal (mismatched staff size) surfaces as a thrown `BridgeRequestError`,
 * never silently collapsed to `null` — the caller must tell "nothing to compare" apart from "these
 * two builds cannot be compared at all". */
export async function queryDiff(
  client: BridgeClient,
  beforeBuild: string,
  afterBuild: string,
  policy?: traceDiff.DiffPolicyDto,
): Promise<traceDiffResult.GeometryDiffDto | null> {
  const result = await client.request<traceDiff.DiffParamsDto, traceDiffResult.DiffResultDto>(
    'trace/diff',
    { 'before-build': beforeBuild, 'after-build': afterBuild, policy },
  );
  return result.diff ?? null;
}

/** `trace/explain` — `null` when `build` names no indexed build. */
export async function queryExplanation(
  client: BridgeClient,
  build: string,
  options?: { page?: number; proximityThreshold?: number; compareWith?: string },
): Promise<traceExplainResult.ExplanationDto | null> {
  const result = await client.request<
    traceExplain.ExplainParamsDto,
    traceExplainResult.ExplainResultDto
  >('trace/explain', {
    build,
    page: options?.page,
    'proximity-threshold': options?.proximityThreshold,
    'compare-with': options?.compareWith,
  });
  return result.explanation ?? null;
}

/** `trace/eval` — evaluation in a fresh, dedicated process. Thrown as a
 * `BridgeRequestError` on trust refusal (see `../trust/withTrustConfirmation.js`) or any other
 * inability to even attempt evaluation; a LilyPond-side failure is data on the returned
 * `SchemeEvalResultDto` instead (its own `completeness`/`stderr`), never thrown. */
export async function evalScheme(
  client: BridgeClient,
  expression: string,
  trust: boolean,
  options?: { entry?: string; profile?: string; timeoutSecs?: number },
): Promise<traceEvalResult.SchemeEvalResultDto> {
  return client.request<traceEval.SchemeEvalParamsDto, traceEvalResult.SchemeEvalResultDto>(
    'trace/eval',
    {
      expression,
      trust,
      entry: options?.entry,
      profile: options?.profile,
      'timeout-secs': options?.timeoutSecs,
    },
  );
}

/** Like {@link evalScheme}, but returns the request's own `cancel()` closure alongside its
 * result — the "mandatory timeout and a visible cancel action, both wired to the existing
 * cancellation ... guarantees `grobtrace::eval` already provides": `trace/eval`'s handler already
 * threads the dispatcher's per-request `CancellationToken` straight into
 * `grobtrace::scheme::process::eval`, so cancelling here is the real, process-tree-terminating
 * cancellation, not a client-side abandon. */
export function evalSchemeCancellable(
  client: BridgeClient,
  expression: string,
  trust: boolean,
  options?: { entry?: string; profile?: string; timeoutSecs?: number },
): { result: Promise<traceEvalResult.SchemeEvalResultDto>; cancel: () => void } {
  return client.requestCancellable<traceEval.SchemeEvalParamsDto, traceEvalResult.SchemeEvalResultDto>(
    'trace/eval',
    {
      expression,
      trust,
      entry: options?.entry,
      profile: options?.profile,
      'timeout-secs': options?.timeoutSecs,
    },
  );
}

/** `trace/breakpoints` — a filter over an already-collected, dedicated debug rebuild's
 * trace; never a live pause inside the user's own build. */
export async function queryBreakpoints(
  client: BridgeClient,
  spec: traceBreakpoints.BreakpointSpecDto,
  options?: { entry?: string; profile?: string },
): Promise<traceBreakpointsResult.BreakpointsResultDto> {
  return client.request<
    traceBreakpoints.BreakpointsParamsDto,
    traceBreakpointsResult.BreakpointsResultDto
  >('trace/breakpoints', { spec, entry: options?.entry, profile: options?.profile });
}

/** `trace/platform-capability` — the Scheme console's own isolation statement, sourced
 * fresh from the backend every session; never hand-copied into this frontend as static text. */
export async function queryPlatformCapability(
  client: BridgeClient,
): Promise<tracePlatformCapabilityResult.PlatformCapabilityDto> {
  return client.request<undefined, tracePlatformCapabilityResult.PlatformCapabilityDto>(
    'trace/platform-capability',
    undefined,
  );
}
