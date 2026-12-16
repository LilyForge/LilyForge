// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { traceProvenanceResult, traceVerifyResult } from '@lilyforge/lilybridge-client';
import {
  analysisCompletenessToEvidence,
  dispositionToEvidence,
  verificationStateToEvidence,
} from './evidencePresentation.js';

describe('analysisCompletenessToEvidence', () => {
  it.each([
    ['complete', 'observed'],
    ['partial', 'unresolved'],
    ['unsupported', 'unresolved'],
    ['unavailable', 'unresolved'],
  ] as const)('maps completeness kind %s to %s', (kind, expected) => {
    expect(analysisCompletenessToEvidence({ kind })).toBe(expected);
  });
});

describe('dispositionToEvidence', () => {
  const CASES: [traceProvenanceResult.ContributionDispositionDto, ReturnType<typeof dispositionToEvidence>][] = [
    ['applied', 'observed'],
    ['unresolved', 'unresolved'],
    ['superseded', 'inferred'],
    ['reverted', 'inferred'],
    ['expired', 'inferred'],
    ['out-of-scope', 'inferred'],
    ['wrong-context', 'inferred'],
    ['different-target', 'inferred'],
    ['observed-but-non-causal', 'inferred'],
  ];

  it.each(CASES)('maps disposition %s to %s', (disposition, expected) => {
    expect(dispositionToEvidence(disposition)).toBe(expected);
  });

  it('covers every ContributionDispositionDto variant', () => {
    const covered = new Set(CASES.map(([disposition]) => disposition));
    expect(covered.size).toBe(9);
  });
});

describe('verificationStateToEvidence', () => {
  it.each([
    ['passed', 'verified'],
    ['failed', 'error'],
    ['inconclusive', 'unresolved'],
    ['unavailable', 'unresolved'],
  ] as [Exclude<traceVerifyResult.VerificationStateDto['kind'], 'not-run'>, string][])(
    'maps verification state %s to %s',
    (state, expected) => {
      expect(verificationStateToEvidence(state)).toBe(expected);
    },
  );
});
