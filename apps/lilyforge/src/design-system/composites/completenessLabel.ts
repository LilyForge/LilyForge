// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A translated label for any `AnalysisCompletenessDto`-shaped value (collisions/spacing/
 * explanation/eval/break-analysis results, `ProvenanceChainDto.completeness`) — the UI-facing
 * counterpart to `evidencePresentation.ts`'s `analysisCompletenessToEvidence` (which only picks a
 * `StatusChip` tone, not the label text). Closes a real gap the design-system
 * audit found in `debugger/spacing/SpacingPanel.tsx`'s own local
 * `completenessLabel()`: a hardcoded, untranslated English string rendered directly in the live
 * UI (not, unlike `debugger/explanation/explanationReport.ts`'s own `completenessText()`, a
 * plain-text Markdown export whose whole output is deliberately unlocalised).
 */

import type { CompletenessLike } from './evidencePresentation.js';

/** The four `AnalysisCompletenessDto`/`ProvenanceChainDto['completeness']` shapes this module
 * actually renders — a structural union broader than any one domain's own type (each domain's
 * `partial` arm carries different extra fields), matched the same way `evidencePresentation.ts`'s
 * own `CompletenessLike` is: by `kind` only, falling back to `undefined` detail for a domain
 * whose `partial`/`unsupported`/`unavailable` arm this function was not given the extra field of. */
export type CompletenessDetail = CompletenessLike & {
  gaps?: { capability: string }[];
  capability?: string;
  detail?: string;
};

/** A `t` function narrow enough to call with a bare key — matches `build/statusPresentation.ts`'s
 * own `Translate` type, the established pattern for this kind of presentation helper. */
type Translate = (key: string, options?: Record<string, unknown>) => string;

export function completenessLabel(t: Translate, completeness: CompletenessLike): string {
  switch (completeness.kind) {
    case 'complete':
      return t('debugger.completeness.complete');
    case 'partial':
      return t('debugger.completeness.partial');
    case 'unsupported':
      return t('debugger.completeness.unsupported');
    case 'unavailable':
      return t('debugger.completeness.unavailable');
    default:
      return completeness.kind satisfies never;
  }
}

/** The backend-supplied specifics (capability ids, a free-text reason) behind a non-`complete`
 * completeness — already-decided data, not a translatable label, exactly like
 * `ProvenanceChainView.tsx`'s own `contribution.reason` rendering. `undefined` for `complete`
 * (nothing to expand) so a caller can use it directly as `StatusChip`'s optional `detail` prop. */
export function completenessDetail(completeness: CompletenessDetail): string | undefined {
  switch (completeness.kind) {
    case 'complete':
      return undefined;
    case 'partial':
      return completeness.gaps?.map((gap) => gap.capability).join(', ');
    case 'unsupported':
      return completeness.capability;
    case 'unavailable':
      return completeness.detail;
    default:
      return completeness.kind satisfies never;
  }
}
