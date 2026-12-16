// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The explanation display: renders `ExplanationDto`'s
 * typed claim/remedy graph — every claim with its `rule_id` (linked to `docs/EXPLANATIONS.md`'s
 * rule catalogue) and its evidence, every remedy with its own official, version-resolved
 * documentation link when one was found. An unsupported/contradictory case renders as exactly
 * that ("unknown from the collected data"), never silently omitted or replaced with a plausible-
 * sounding guess. Report export copies the same typed model's own Markdown rendering
 * (`explanationReport.ts`) to the clipboard — never a separate hand-written summary.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import type { traceExplainResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useBuildStore } from '../../stores/buildStore.js';
import { Button, Input } from '../../design-system/primitives/index.js';
import {
  EmptyState,
  StatusChip,
  analysisCompletenessToEvidence,
  completenessLabel,
  completenessDetail,
} from '../../design-system/composites/index.js';
import { useExplanationStore, type ExplanationFilters } from './explanationStore.js';
import { mostRecentInstrumentedBuild } from '../../grob/mostRecentInstrumentedBuild.js';
import { renderExplanationReport } from './explanationReport.js';
import { RebuildWithInspectionAction } from '../shared/RebuildWithInspectionAction.js';
import { InspectionActivity } from '../../build/activity/BuildActivity.js';
import './ExplanationPanel.css';

const RISK_LABEL_KEYS: Record<traceExplainResult.RemedyRiskDto, string> = {
  low: 'debugger.explanation.risk.low',
  medium: 'debugger.explanation.risk.medium',
  high: 'debugger.explanation.risk.high',
};

const EXPLANATIONS_DOC_URL = 'https://github.com/LilyForge/LilyForge/blob/main/docs/EXPLANATIONS.md';

/* eslint-disable no-restricted-syntax -- presentation-only: formatting an already-classified
   `SubjectDto`/`ClaimValueDto` for display, over the closed vocabulary
   `crates/lilybridge/src/dto/trace.rs` already defines — no branch below decides what the claim
   *means*, only how its already-decided shape is spelled out as text. */
function subjectLabel(subject: traceExplainResult.SubjectDto): string {
  switch (subject.kind) {
    case 'grob':
      return subject.grob['grob-type'];
    case 'pair':
      return `${subject.left['grob-type']} / ${subject.right['grob-type']}`;
    case 'build':
      return '(build)';
    default:
      return String(subject satisfies never);
  }
}

function objectLabel(object: traceExplainResult.ClaimValueDto): string {
  switch (object.kind) {
    case 'tag':
      return object.value;
    case 'number':
      return String(object.value);
    case 'grob':
      return object.value['grob-type'];
    case 'text':
      return object.value;
    default:
      return String(object satisfies never);
  }
}
/* eslint-enable no-restricted-syntax */

export function ExplanationPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const history = useBuildStore((store) => store.history);
  const buildError = useBuildStore((store) => store.error);

  const buildId = useExplanationStore((store) => store.buildId);
  const setBuildId = useExplanationStore((store) => store.setBuildId);
  const filters = useExplanationStore((store) => store.filters);
  const setFilters = useExplanationStore((store) => store.setFilters);
  const status = useExplanationStore((store) => store.status);
  const explanation = useExplanationStore((store) => store.explanation);
  const runQuery = useExplanationStore((store) => store.runQuery);

  const [compareWith, setCompareWith] = useState('');
  const [copied, setCopied] = useState(false);

  const instrumented = useMemo(() => mostRecentInstrumentedBuild(history), [history]);

  useEffect(() => {
    setBuildId(instrumented?.id ?? null);
  }, [instrumented?.id, setBuildId]);

  useEffect(() => {
    if (buildId && client) {
      void runQuery(client);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [buildId, filters, client]);

  const handleApplyCompare = (): void => {
    const next: ExplanationFilters = { ...filters, compareWith: compareWith.trim() || undefined };
    setFilters(next);
  };

  const handleCopyReport = (): void => {
    if (!explanation) {
      return;
    }
    void navigator.clipboard.writeText(renderExplanationReport(explanation)).then(() => {
      setCopied(true);
      setTimeout(() => { setCopied(false); }, 2000);
    });
  };

  if (!buildId) {
    return (
      <div className="lf-explanation lf-explanation--empty">
        <InspectionActivity
          fallback={
            <EmptyState
              icon="message-circle-question"
              message={t('debugger.explanation.noInstrumentedData')}
              action={<RebuildWithInspectionAction />}
            />
          }
        />
        {buildError ? (
          <p className="lf-explanation__error" role="alert">
            {t('build.manager.error', { message: buildError.message })}
          </p>
        ) : null}
      </div>
    );
  }

  return (
    <div className="lf-explanation">
      <div className="lf-panel-toolbar lf-explanation__filters">
        <Input
          variant="bare"
          label={t('debugger.explanation.compareBuildId')}
          placeholder={t('debugger.explanation.compareBuildId')}
          value={compareWith}
          onChange={setCompareWith}
        />
        <Button variant="ghost" size="sm" onPress={handleApplyCompare}>{t('debugger.explanation.applyCompare')}</Button>
        <Button variant="ghost" size="sm" onPress={handleCopyReport} isDisabled={!explanation}>
          {copied ? t('debugger.explanation.copied') : t('debugger.explanation.copyReport')}
        </Button>
        {/* Conformance fix: previously reachable only from the empty state before any
            instrumented build existed — once one did, there was no way to ask for a fresh one
            after editing the score. */}
        <RebuildWithInspectionAction variant="ghost" size="sm" />
      </div>
      <div className="lf-explanation__activity">
        <InspectionActivity />
      </div>
      {buildError ? (
        <p className="lf-explanation__error" role="alert">
          {t('build.manager.error', { message: buildError.message })}
        </p>
      ) : null}

      {status === 'loading' ? (
        <p>{t('debugger.explanation.loading')}</p>
      ) : explanation ? (
        <>
          {/* Said only when the analysis is short of complete: that is the news. */}
          {explanation.completeness.kind !== 'complete' ? (
            <p className="lf-explanation__completeness">
              <StatusChip
                tone={analysisCompletenessToEvidence(explanation.completeness)}
                label={completenessLabel(t, explanation.completeness)}
                detail={completenessDetail(explanation.completeness)}
              />
            </p>
          ) : null}
          {explanation.narrative ? (
            <p className="lf-explanation__narrative">{explanation.narrative}</p>
          ) : null}

          <h3 className="lf-label-micro">{t('debugger.explanation.claimsTitle')}</h3>
          {explanation.claims.length === 0 ? (
            <EmptyState variant="inline" message={t('debugger.explanation.noClaims')} />
          ) : (
            <ul className="lf-explanation__claims">
              {explanation.claims.map((claim, index) => (
                <li key={index}>
                  <span>
                    {subjectLabel(claim.subject)} {claim.predicate} {objectLabel(claim.object)}
                  </span>
                  <span className="lf-explanation__meta">
                    {claim.evidence.length > 0 ? (
                      <span>
                        {t('debugger.explanation.evidenceCount', { count: claim.evidence.length })}
                      </span>
                    ) : null}
                    {/* The rule's identifier is for whoever looks the rule up, so it is the
                        link's name and tooltip rather than the first thing on the line. */}
                    <a
                      href={EXPLANATIONS_DOC_URL}
                      target="_blank"
                      rel="noreferrer"
                      title={claim['rule-id']}
                      aria-label={t('debugger.explanation.ruleNamed', { rule: claim['rule-id'] })}
                    >
                      {t('debugger.explanation.rule')}
                    </a>
                  </span>
                </li>
              ))}
            </ul>
          )}

          <h3 className="lf-label-micro">{t('debugger.explanation.remediesTitle')}</h3>
          {explanation.remedies.length === 0 ? (
            <EmptyState variant="inline" message={t('debugger.explanation.noRemedies')} />
          ) : (
            <ul className="lf-explanation__remedies">
              {explanation.remedies.map((remedy, index) => (
                <li key={index}>
                  <span>{remedy.condition}</span>
                  <span className="lf-explanation__meta">
                    <span>{t(RISK_LABEL_KEYS[remedy.risk])}</span>
                    {remedy.documentation ? (
                      <a href={remedy.documentation.url} target="_blank" rel="noreferrer">
                        {t('debugger.explanation.officialDocs', {
                          line: remedy.documentation['lilypond-line'],
                        })}
                      </a>
                    ) : null}
                  </span>
                </li>
              ))}
            </ul>
          )}
        </>
      ) : (
        <EmptyState icon="message-circle-question" message={t('debugger.explanation.empty')} />
      )}
    </div>
  );
}
