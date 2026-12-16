// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Scheme console: an expression input evaluated
 * through `trace/eval` — a dedicated, isolated process, never the user's own build — with the
 * platform's own, freshly-queried isolation statement shown before every session
 * (`docs/SCHEME-DEBUGGER.md` §6, projected through `trace/platform-capability`, never hand-copied
 * static text), a mandatory timeout and a visible cancel action, and a callback-breakpoint filter
 * builder explicitly scoped as a dedicated debug run over an already-collected trace — never
 * presented as live-stepping the artifact-producing build.
 */

import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';
import { useBridgeClient } from '../../bridge/BridgeContext.js';
import { Button, Table, StaticTable, TextArea, Input, type TableRow } from '../../design-system/primitives/index.js';
import { useSchemeConsoleStore } from './schemeConsoleStore.js';
import { schemeValueDisplay } from './schemeValueDisplay.js';
import { withTrustConfirmation } from '../../trust/withTrustConfirmation.js';
import { EmptyState } from '../../design-system/composites/index.js';
import './SchemeConsolePanel.css';

export function SchemeConsolePanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();

  const capability = useSchemeConsoleStore((store) => store.capability);
  const capabilityError = useSchemeConsoleStore((store) => store.capabilityError);
  const loadCapability = useSchemeConsoleStore((store) => store.loadCapability);
  const expression = useSchemeConsoleStore((store) => store.expression);
  const setExpression = useSchemeConsoleStore((store) => store.setExpression);
  const setTimeoutSecs = useSchemeConsoleStore((store) => store.setTimeoutSecs);
  const evalStatus = useSchemeConsoleStore((store) => store.evalStatus);
  const evalError = useSchemeConsoleStore((store) => store.evalError);
  const evalResult = useSchemeConsoleStore((store) => store.evalResult);
  const evaluate = useSchemeConsoleStore((store) => store.evaluate);
  const cancelEvaluation = useSchemeConsoleStore((store) => store.cancelEvaluation);

  const breakpointFilter = useSchemeConsoleStore((store) => store.breakpointFilter);
  const setBreakpointFilter = useSchemeConsoleStore((store) => store.setBreakpointFilter);
  const breakpointsStatus = useSchemeConsoleStore((store) => store.breakpointsStatus);
  const breakpointsResult = useSchemeConsoleStore((store) => store.breakpointsResult);
  const runBreakpoints = useSchemeConsoleStore((store) => store.runBreakpoints);

  const [timeoutInput, setTimeoutInput] = useState('');

  useEffect(() => {
    if (client && !capability) {
      void loadCapability(client);
    }
  }, [client, capability, loadCapability]);

  const handleEvaluate = (): void => {
    if (!client || !expression.trim()) {
      return;
    }
    void withTrustConfirmation(t('debugger.scheme.evaluateReason'), (trust) =>
      evaluate(client, trust),
    ).catch(() => {
      // The store's own `evalError`/`evalStatus` already carry the failure for display; nothing
      // further to do with the rejection here.
    });
  };

  const handleRunBreakpoints = (): void => {
    if (client) {
      void runBreakpoints(client);
    }
  };

  const capabilityRows: TableRow[] = (capability?.mechanisms ?? []).map((mechanism, index) => ({
    id: String(index),
    cells: {
      mechanism: mechanism.mechanism,
      stops: mechanism.stops,
      'enforced-on': mechanism['enforced-on'],
      'real-boundary': mechanism['real-boundary']
        ? t('debugger.scheme.realBoundaryYes')
        : t('debugger.scheme.realBoundaryNo', { caveat: mechanism.caveat ?? '' }),
    },
  }));

  const breakpointRows: TableRow[] = (breakpointsResult?.snapshots ?? []).map((snapshot, index) => ({
    id: String(index),
    cells: {
      hit: String(snapshot['hit-number']),
      kind: snapshot.event.kind.kind,
      context: snapshot.event['context-path'].join('/') || t('debugger.scheme.noContext'),
      grob: snapshot.grob ? snapshot.grob['grob-type'] : '—',
    },
  }));

  return (
    <div className="lf-scheme-console">
      <section className="lf-scheme-console__eval">
        <TextArea
          label={t('debugger.scheme.expression')}
          placeholder={t('debugger.scheme.expressionPlaceholder')}
          value={expression}
          onChange={setExpression}
        />
        <div className="lf-scheme-console__eval-controls">
          <Input
            label={t('debugger.scheme.timeout')}
            placeholder="10"
            value={timeoutInput}
            onChange={(value) => {
              setTimeoutInput(value);
              setTimeoutSecs(value.trim() ? Number(value) : undefined);
            }}
          />
          <Button
            onPress={handleEvaluate}
            isDisabled={!client || evalStatus === 'evaluating' || !expression.trim()}
          >
            {evalStatus === 'evaluating' ? t('debugger.scheme.evaluating') : t('debugger.scheme.evaluate')}
          </Button>
          {evalStatus === 'evaluating' ? (
            <Button variant="ghost" onPress={cancelEvaluation}>
              {t('debugger.scheme.cancel')}
            </Button>
          ) : null}
        </div>
        {evalError ? <p className="lf-scheme-console__error">{evalError}</p> : null}

        {evalResult ? (
          <div className="lf-scheme-console__result">
            <p>
              <strong>{t('debugger.scheme.resultValue')}</strong>{' '}
              {evalResult.value ? schemeValueDisplay(evalResult.value) : t('debugger.scheme.noValue')}
            </p>
            <p className="lf-scheme-console__meta">
              {t('debugger.scheme.durationAndCompleteness', {
                ms: evalResult['duration-ms'],
                kind: evalResult.completeness.kind,
              })}
            </p>
            {evalResult.stdout ? (
              <pre className="lf-scheme-console__stream">{evalResult.stdout}</pre>
            ) : null}
            {evalResult.stderr ? (
              <pre className="lf-scheme-console__stream lf-scheme-console__stream--stderr">
                {evalResult.stderr}
              </pre>
            ) : null}
          </div>
        ) : null}
      </section>

      {/* What the sandbox does and does not stop, under the input: above it, it pushed the thing
          the panel is for below the fold. Open unless folded, because what is and is not a real
          boundary is to be read, not assumed. */}
      <section className="lf-scheme-console__capability">
        {capability ? (
          <>
            <p className="lf-scheme-console__summary">{capability.summary}</p>
            <details className="lf-scheme-console__isolation" open>
              <summary>{t('debugger.scheme.isolationTitle')}</summary>
              <p className="lf-scheme-console__os">{t('debugger.scheme.platform', { os: capability.os })}</p>
              <StaticTable
                aria-label={t('debugger.scheme.isolationTable')}
                columns={[
                  { id: 'mechanism', label: t('debugger.scheme.columnMechanism') },
                  { id: 'stops', label: t('debugger.scheme.columnStops') },
                  { id: 'enforced-on', label: t('debugger.scheme.columnEnforcedOn') },
                  { id: 'real-boundary', label: t('debugger.scheme.columnRealBoundary') },
                ]}
                rows={capabilityRows}
              />
            </details>
          </>
        ) : capabilityError ? (
          <p className="lf-scheme-console__error">
            {t('debugger.scheme.capabilityError', { error: capabilityError })}
          </p>
        ) : (
          <p>{t('debugger.scheme.loadingCapability')}</p>
        )}
      </section>
      <section className="lf-scheme-console__breakpoints">
        <h3 className="lf-label-micro">{t('debugger.scheme.breakpointsTitle')}</h3>
        <p className="lf-scheme-console__hint">{t('debugger.scheme.breakpointsHint')}</p>
        <div className="lf-scheme-console__breakpoint-filter">
          <Input
            label={t('debugger.scheme.grobType')}
            value={breakpointFilter.grobType}
            onChange={(value) => { setBreakpointFilter({ ...breakpointFilter, grobType: value }); }}
          />
          <Input
            label={t('debugger.scheme.property')}
            value={breakpointFilter.property}
            onChange={(value) => { setBreakpointFilter({ ...breakpointFilter, property: value }); }}
          />
          <Input
            label={t('debugger.scheme.contextPrefix')}
            placeholder="Voice=one/Staff"
            value={breakpointFilter.contextPrefix}
            onChange={(value) => { setBreakpointFilter({ ...breakpointFilter, contextPrefix: value }); }}
          />
          <Input
            label={t('debugger.scheme.hitCount')}
            value={breakpointFilter.hitCount}
            onChange={(value) => { setBreakpointFilter({ ...breakpointFilter, hitCount: value }); }}
          />
          <Button
            onPress={handleRunBreakpoints}
            isDisabled={!client || breakpointsStatus === 'running'}
          >
            {breakpointsStatus === 'running' ? t('debugger.scheme.breakpointsRunning') : t('debugger.scheme.breakpointsRun')}
          </Button>
        </div>

        {breakpointsResult ? (
          breakpointsResult.snapshots.length > 0 ? (
            <Table
              aria-label={t('debugger.scheme.breakpointsTable')}
              columns={[
                { id: 'hit', label: t('debugger.scheme.columnHit') },
                { id: 'kind', label: t('debugger.scheme.columnEventKind') },
                { id: 'context', label: t('debugger.scheme.columnContext') },
                { id: 'grob', label: t('debugger.scheme.columnGrobType') },
              ]}
              rows={breakpointRows}
            />
          ) : (
            <EmptyState variant="inline" message={t('debugger.scheme.breakpointsEmpty')} />
          )
        ) : null}
      </section>
    </div>
  );
}
