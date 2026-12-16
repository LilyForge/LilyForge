// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Renders `VerificationStateDto` honestly — every one
 * of its five cases distinct, never collapsed, and a `Failed`/`Inconclusive` state is never
 * silently treated as good news.
 */

import { useTranslation } from 'react-i18next';
import type { traceProposeResult } from '@lilyforge/lilybridge-client';
import { StatusChip, verificationStateToEvidence } from '../../design-system/composites/index.js';
import './VerificationStatus.css';

export interface VerificationStatusProps {
  verification: traceProposeResult.OverrideProposalDto['verification'];
}

export function VerificationStatus({ verification }: VerificationStatusProps): React.JSX.Element {
  const { t } = useTranslation();

  if (verification.kind === 'not-run') {
    // The Override Generator's own empty state — no chip: nothing has been claimed yet, per
    // `evidencePresentation.ts`'s own doc on why `not-run` is excluded from its adapter.
    return <p className="lf-verification-status">{t('overrideGenerator.verification.notRun')}</p>;
  }

  const tone = verificationStateToEvidence(verification.kind);

  switch (verification.kind) {
    case 'passed':
      return (
        <div className="lf-verification-status">
          <StatusChip tone={tone} label={t('overrideGenerator.verification.passed')} />
        </div>
      );
    case 'failed':
      return (
        <div className="lf-verification-status">
          <StatusChip tone={tone} label={t('overrideGenerator.verification.failed')} />
          {verification.evidence.length > 0 && (
            <ul>
              {verification.evidence.map((evidence, index) => (
                <li key={index}>{JSON.stringify(evidence)}</li>
              ))}
            </ul>
          )}
        </div>
      );
    case 'inconclusive':
      return (
        <div className="lf-verification-status">
          <StatusChip tone={tone} label={t('overrideGenerator.verification.inconclusive')} />
        </div>
      );
    case 'unavailable':
      return (
        <div className="lf-verification-status">
          <StatusChip tone={tone} label={t('overrideGenerator.verification.unavailable')} />
        </div>
      );
  }
}
