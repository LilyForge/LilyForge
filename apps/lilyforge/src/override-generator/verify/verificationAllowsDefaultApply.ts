// SPDX-License-Identifier: GPL-3.0-or-later

import type { traceProposeResult } from '@lilyforge/lilybridge-client';

/** Whether the default "Apply" action may proceed without the separate, clearly-labelled "apply
 * anyway" path: "a Failed or Inconclusive verification
 * does not silently apply the edit." `NotRun`/`Unavailable` are gating too: neither one confirmed
 * anything, so treating either as good news would be exactly the false-certainty failure mode
 * this whole feature exists to prevent. */
export function verificationAllowsDefaultApply(
  verification: traceProposeResult.OverrideProposalDto['verification'],
): boolean {
  return verification.kind === 'passed';
}
