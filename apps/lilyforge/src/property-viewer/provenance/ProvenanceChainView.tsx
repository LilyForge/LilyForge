// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * One property's provenance chain: every contribution
 * considered, its disposition rendered honestly and distinctly — all nine
 * `ContributionDispositionDto` variants, including the non-winning ones, never collapsed to a
 * generic "rejected" — and an unresolved chain (`winner: null`) shown as visibly unresolved, never
 * as a guessed value. A mis-scoped contribution (`wrong-context`/`out-of-scope`) renders its own
 * `reason` alongside the badge, the "why it didn't win" context the design requires.
 */

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import * as monaco from 'monaco-editor/editor/editor.api';
import type { traceProvenanceResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { useLspClient } from '../../editor/lsp/LspClientContext.js';
import { useProjectStore } from '../../stores/projectStore.js';
import { useTabsStore } from '../../editor/tabs/tabsStore.js';
import { useActiveSourceUri } from '../../editor/sync/activeSourceUri.js';
import { openFileAtPosition } from '../../editor/sync/fileSync.js';
import { relativeToRoot } from '../../build/output/logLines.js';
import { fetchProvenance } from '../../trace/traceActions.js';
import { Button } from '../../design-system/primitives/index.js';
import { StatusChip, dispositionToEvidence } from '../../design-system/composites/index.js';
import type { grobInspectResult } from '@lilyforge/lilybridge-client';
import './ProvenanceChainView.css';

export interface ProvenanceChainViewProps {
  buildId: string;
  grob: grobInspectResult.GrobIdDto;
  propertyPath: readonly string[];
}

const DISPOSITION_LABEL_KEYS: Record<
  traceProvenanceResult.ProvenanceContributionDto['disposition'],
  string
> = {
  applied: 'propertyViewer.disposition.applied',
  superseded: 'propertyViewer.disposition.superseded',
  reverted: 'propertyViewer.disposition.reverted',
  expired: 'propertyViewer.disposition.expired',
  'out-of-scope': 'propertyViewer.disposition.outOfScope',
  'wrong-context': 'propertyViewer.disposition.wrongContext',
  'different-target': 'propertyViewer.disposition.differentTarget',
  'observed-but-non-causal': 'propertyViewer.disposition.observedButNonCausal',
  unresolved: 'propertyViewer.disposition.unresolved',
};

const ORIGIN_LABEL_KEYS: Record<
  traceProvenanceResult.ProvenanceContributionDto['origin'],
  string
> = {
  'builtin-default': 'propertyViewer.origin.builtinDefault',
  override: 'propertyViewer.origin.override',
  once: 'propertyViewer.origin.once',
  tweak: 'propertyViewer.origin.tweak',
  revert: 'propertyViewer.origin.revert',
  'context-set': 'propertyViewer.origin.contextSet',
  'grob-created': 'propertyViewer.origin.grobCreated',
  'engraver-assigned': 'propertyViewer.origin.engraverAssigned',
  'property-observed': 'propertyViewer.origin.propertyObserved',
};

/* eslint-disable no-restricted-syntax -- presentation-only: formatting an already-classified
   `ObservedValueDto`/`EvidenceRefDto` for display, over the closed vocabulary
   `crates/lilybridge/src/dto/trace.rs` already defines — no branch below decides what the value
   or evidence *means*, only how its already-decided shape is spelled out as text. */
function formatValue(value: traceProvenanceResult.ObservedValueDto | null | undefined): string {
  if (!value) {
    return '—';
  }
  switch (value.kind) {
    case 'bool':
      return String(value.value);
    case 'number':
      return String(value.value);
    case 'symbol':
    case 'str':
      return value.value;
    case 'pair':
      return `(${value.first} . ${value.second})`;
    case 'callback':
      return value.name ? `#<callback ${value.name}>` : '#<callback>';
    case 'unrepresentable':
      return '#<unrepresentable>';
  }
}

/** Where a source location is, as the Problems panel writes one: the path inside the project and
 * the 1-based line, never a `file://` URI with the user's whole home directory in it. */
function formatLocation(
  location: traceProvenanceResult.LocationDto,
  root: string | undefined,
): string {
  const path = relativeToRoot(monaco.Uri.parse(location.uri).fsPath, root);
  return `${path}:${String(location.range.start.line + 1)}`;
}

function formatEvidence(
  evidence: traceProvenanceResult.EvidenceRefDto,
  root: string | undefined,
): string {
  switch (evidence.kind) {
    case 'source':
      return formatLocation(evidence.location, root);
    case 'trace':
      return `trace #${String(evidence.sequence)}`;
    case 'manifest':
      return `manifest: ${evidence.field}`;
    case 'builtin':
      return `builtin: ${evidence.name}`;
    case 'geometry':
      return `geometry: ${evidence.field}`;
  }
}
/* eslint-enable no-restricted-syntax */

export function ProvenanceChainView({
  buildId,
  grob,
  propertyPath,
}: ProvenanceChainViewProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const sourceUri = useActiveSourceUri();

  // `undefined` while a fetch is in flight (or none has been needed yet); `null`/a chain once one
  // resolves. Deliberately never set synchronously from the effect body for the "no client/source
  // yet" case — that case is a *derived* value (`chain` below), not state, so the effect itself
  // only ever calls `setFetchedChain` from its own async continuation.
  const [fetchedChain, setFetchedChain] = useState<
    traceProvenanceResult.ProvenanceChainDto | null | undefined
  >(undefined);
  // The explicit "Get trace evidence" action below: `false` is the cheap, manifest-only fetch this
  // view always did; the user flips this to `true` to trigger a real, narrowly-filtered
  // instrumented rebuild (`traceActions.ts::fetchProvenance`'s own doc) — never automatic. Its
  // own `onPress` handler also resets `fetchedChain` to `undefined` synchronously (a plain event
  // handler, not an effect body, so the "no synchronous setState in an effect" rule this file's
  // own history already ran into does not apply) — that is what makes the loading branch below
  // show `collectingTrace` instead of the stale, pre-trace chain while the rebuild runs.
  const [withTrace, setWithTrace] = useState(false);

  useEffect(() => {
    if (!client || !sourceUri) {
      return;
    }
    let cancelled = false;
    fetchProvenance(client, buildId, sourceUri, grob, propertyPath, { withTrace })
      .then((result) => {
        if (!cancelled) {
          setFetchedChain(result);
        }
      })
      .catch(() => {
        if (!cancelled) {
          setFetchedChain(null);
        }
      });
    return () => {
      cancelled = true;
    };
    // `grob`/`propertyPath` are freshly-constructed objects/arrays from the caller on every
    // render; re-fetching only when their *content* changes (not their identity) is exactly what
    // `JSON.stringify` in the dependency array below buys, matching this file's own "no
    // unnecessary re-fetch" goal without a deep-equality library for two small, plain values.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [client, buildId, sourceUri, JSON.stringify(grob), JSON.stringify(propertyPath), withTrace]);

  // The "no client yet" / "no active source file" case is derived, not state — see
  // `fetchedChain`'s own doc for why.
  const chain = !client || !sourceUri ? null : fetchedChain;

  const jumpTo = (location: traceProvenanceResult.LocationDto): void => {
    if (!client || !lsp || !root || !activeGroupId) {
      return;
    }
    const path = relativeToRoot(monaco.Uri.parse(location.uri).fsPath, root);
    void openFileAtPosition(root, path, location.range.start, activeGroupId, client, lsp);
  };

  if (chain === undefined) {
    return (
      <p className="lf-provenance-chain__status">
        {withTrace ? t('propertyViewer.collectingTrace') : t('propertyViewer.loadingChain')}
      </p>
    );
  }
  if (chain === null) {
    return <p className="lf-provenance-chain__status">{t('propertyViewer.noChain')}</p>;
  }

  // The on-demand trace evidence: offered only while the chain's own completeness genuinely
  // reports no trace was available, and only once — a chain that is `unavailable` even after a
  // trace-collecting rebuild ran (`withTrace` already `true`) means the rebuild itself found
  // nothing to say, not that asking again would help.
  const canRequestTrace = !withTrace && chain.completeness.kind === 'unavailable';

  return (
    <div className="lf-provenance-chain">
      <div className="lf-provenance-chain__observed">
        <span>{t('propertyViewer.observedValue')}:</span> {formatValue(chain.observed)}
      </div>

      {canRequestTrace && (
        <Button
          variant="secondary"
          onPress={() => {
            setFetchedChain(undefined);
            setWithTrace(true);
          }}
        >
          {t('propertyViewer.getTraceEvidence')}
        </Button>
      )}

      {chain.winner === null || chain.winner === undefined ? (
        <p className="lf-provenance-chain__unresolved-banner" role="status">
          {t('propertyViewer.chainUnresolved')}
        </p>
      ) : null}

      <ol className="lf-provenance-chain__contributions">
        {chain.contributions.map((contribution, index) => (
          <li
            key={index}
            className={
              index === chain.winner
                ? 'lf-provenance-chain__contribution lf-provenance-chain__contribution--winner'
                : 'lf-provenance-chain__contribution'
            }
          >
            <StatusChip
              tone={dispositionToEvidence(contribution.disposition)}
              label={t(DISPOSITION_LABEL_KEYS[contribution.disposition])}
              className="lf-provenance-chain__disposition"
            />
            {/* `applied` is a disposition ("well-supported, in contention"), not a verdict: an
                ambiguous chain has several applied contributions and no winner at all, so the
                label above must not claim one. The winner is a separate fact and gets its own
                marker, on the one contribution `chain.winner` actually names. */}
            {index === chain.winner && (
              <span className="lf-provenance-chain__winner-badge">
                {t('propertyViewer.isWinner')}
              </span>
            )}
            <span className="lf-provenance-chain__origin">
              {t(ORIGIN_LABEL_KEYS[contribution.origin])}
            </span>
            <span className="lf-provenance-chain__value">{formatValue(contribution.value)}</span>
            <p className="lf-provenance-chain__reason">{contribution.reason}</p>
            {contribution.evidence.length > 0 && (
              <ul className="lf-provenance-chain__evidence">
                {contribution.evidence.map((evidence, evidenceIndex) => (
                  <li key={evidenceIndex}>{formatEvidence(evidence, root)}</li>
                ))}
              </ul>
            )}
            {contribution.source && (
              <Button
                variant="ghost"
                onPress={() => {
                  if (contribution.source) {
                    jumpTo(contribution.source);
                  }
                }}
              >
                {t('propertyViewer.jumpToSource')}
              </Button>
            )}
          </li>
        ))}
      </ol>
    </div>
  );
}
