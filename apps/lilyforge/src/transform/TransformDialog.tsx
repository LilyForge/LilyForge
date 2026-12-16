// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The transformation dialog. Parameters come from the Rust catalogue; every
 * value shown after that — summary, assumptions, diff, verification, refusal — is exactly what
 * `transform/plan` returned. The dialog validates shapes as the user types and previews
 * automatically once the parameters are complete; it applies only on an explicit press, only a
 * plan re-analysis did not contradict, and an inconclusive plan only through a separately
 * labelled action.
 */

import { useEffect, useMemo } from 'react';
import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { X as CloseIcon } from 'lucide-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { StatusChip } from '../design-system/composites/index.js';
import { Button, Checkbox, Input, Select } from '../design-system/primitives/index.js';
import '../design-system/primitives/Dialog.css';
import { DiffView } from '../override-generator/diff/DiffView.js';
import { OPERATION_IDS, buildOperation, visibleParameters, type OperationId } from './transformRequest.js';
import { InlineCode } from './inlineCode.js';
import { useTransformStore } from './transformStore.js';
import './TransformDialog.css';

/** How long after the last keystroke a complete set of parameters is previewed. */
const PREVIEW_DELAY_MS = 350;

export function TransformDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const store = useTransformStore();
  const { open, catalog, operationId, values, result, status, check, outcome, generation } = store;

  useEffect(() => {
    if (open && client) {
      void store.loadCatalog(client).catch(() => undefined);
    }
    // `store` is a stable zustand object; only opening, the file and the client matter here.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, client, store.target?.path]);

  const info = catalog?.operations.find((operation) => operation.id === operationId);
  const built = useMemo(() => (info ? buildOperation(info, values) : null), [info, values]);

  // Live preview: plan once the parameters are complete and have stopped changing.
  useEffect(() => {
    if (!open || !client || !built?.operation || status !== 'idle') {
      return undefined;
    }
    const timer = setTimeout(() => { void useTransformStore.getState().plan(client); }, PREVIEW_DELAY_MS);
    return () => { clearTimeout(timer); };
  }, [open, client, built, status, generation]);

  const plan = result?.plan ?? null;
  const refusal = result?.refusal ?? null;
  const state = plan?.verification.state;
  const canApply = plan !== null && plan.applicable && (state === 'verified' || state === 'not-claimed');
  const canApplyAnyway = plan !== null && plan.applicable && state === 'inconclusive';

  const database = result?.database ?? catalog?.database ?? null;

  const operationItems = OPERATION_IDS.map((id) => ({ id, label: t(`transform.operations.${id}`) }));

  return (
    <ModalOverlay isOpen={open} onOpenChange={(isOpen) => { if (!isOpen) store.close(); }} isDismissable className="lf-dialog__overlay">
      <Modal className="lf-dialog__modal lf-transform__modal">
        <AriaDialog aria-label={t('transform.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">{t('transform.title')}</Heading>
            <AriaButton className="lf-dialog__close" onPress={store.close} aria-label={t('common.close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>
          <div className="lf-dialog__body lf-transform">
            <Select
              label={t('transform.operation')}
              items={operationItems}
              value={operationId}
              onChange={(key) => { store.selectOperation(String(key) as OperationId); }}
            />
            {info ? (
              <div className="lf-transform__parameters">
                <p className="lf-transform__target">{t(`transform.targets.${info.target}`)}</p>
                {database ? (
                  <p className="lf-transform__target" role="note">
                    {t(`transform.database.${database.source}`, { version: database.version, entry: database.entry })}
                    {!database.exact && database.requested
                      ? ` ${t('transform.databaseApproximate', { requested: database.requested, version: database.version })}`
                      : null}
                  </p>
                ) : null}
                {visibleParameters(info, values).map((parameter) => {
                  const problem = built?.problems[parameter.name];
                  const label = t(`transform.parameters.${parameter.name}`);
                  if (parameter.kind === 'flag') {
                    return (
                      <Checkbox
                        key={parameter.name}
                        label={label}
                        isSelected={values[parameter.name] === true}
                        onChange={(selected) => { store.setValue(parameter.name, selected); }}
                      />
                    );
                  }
                  const choices = parameter.kind === 'choice'
                    ? parameter.choices
                    : parameter.name === 'language' ? (catalog?.languages ?? [])
                      : parameter.name === 'context' ? (catalog?.contexts ?? []) : null;
                  if (choices) {
                    return (
                      <Select
                        key={parameter.name}
                        label={label}
                        items={choices.map((choice) => ({ id: choice, label: parameter.kind === 'choice' ? t(`transform.choices.${choice}`) : choice }))}
                        value={typeof values[parameter.name] === 'string' ? (values[parameter.name] as string) : null}
                        onChange={(key) => { store.setValue(parameter.name, String(key)); }}
                      />
                    );
                  }
                  return (
                    <Input
                      key={parameter.name}
                      label={label}
                      isRequired={parameter.required}
                      value={typeof values[parameter.name] === 'string' ? (values[parameter.name] as string) : ''}
                      onChange={(value) => { store.setValue(parameter.name, value); }}
                      description={t(`transform.hints.${parameter.kind}`)}
                      errorMessage={problem ? t(problem) : undefined}
                      isInvalid={problem !== undefined && typeof values[parameter.name] === 'string'}
                    />
                  );
                })}
              </div>
            ) : (
              <p role="status">{t('transform.loading')}</p>
            )}

            {status === 'planning' ? <p role="status">{t('transform.planning')}</p> : null}
            {status === 'error' ? <p role="alert" className="lf-transform__error">{t('transform.planFailed')}</p> : null}

            {refusal ? (
              <div role="alert" className="lf-transform__refusal">
                <StatusChip tone="warning" label={t(`transform.refusals.${refusal.kind}`)} />
                <p><InlineCode text={refusal.message} /></p>
              </div>
            ) : null}

            {plan ? (
              <section className="lf-transform__plan" aria-label={t('transform.preview')}>
                <h3><InlineCode text={plan.title} /></h3>
                <ul className="lf-transform__summary">
                  {plan.summary.map((line) => <li key={line}><InlineCode text={line} /></li>)}
                </ul>
                {plan.assumptions.length > 0 ? (
                  <div className="lf-transform__assumptions">
                    <h4>{t('transform.assumptions')}</h4>
                    <ul>{plan.assumptions.map((note) => <li key={note.code}><InlineCode text={note.message} /></li>)}</ul>
                  </div>
                ) : null}
                <div className="lf-transform__verification">
                  <StatusChip
                    tone={state === 'verified' ? 'verified' : state === 'failed' ? 'error' : state === 'inconclusive' ? 'unresolved' : 'info'}
                    label={state === 'verified' || state === 'inconclusive'
                      ? t(`transform.verification.${state}`, { count: plan.verification.events })
                      : t(`transform.verification.${plan.verification.state}`)}
                  />
                  {plan.verification.reason ? <p><InlineCode text={plan.verification.reason} /></p> : null}
                  {plan.verification.mismatches.length > 0 ? (
                    <ul>
                      {plan.verification.mismatches.map((mismatch) => (
                        <li key={`${mismatch.root}:${String(mismatch.event)}`}>
                          {t('transform.mismatch', { root: mismatch.root, event: mismatch.event + 1, expected: mismatch.expected, found: mismatch.found })}
                        </li>
                      ))}
                    </ul>
                  ) : null}
                </div>
                <DiffView diff={plan.diff} />
                {check?.stale ? (
                  <p role="alert" className="lf-transform__error">
                    {check.refusal ? <InlineCode text={check.refusal.message} /> : t('transform.checkStale')}
                  </p>
                ) : null}
                {check && !check.stale ? (
                  <ul className="lf-transform__check" role="status">
                    {check.documents.map((document) => (
                      <li key={document.path}>
                        {document.introduced.length === 0
                          ? t('transform.checkClean', { path: document.path })
                          : t('transform.checkIntroduced', { path: document.path, count: document.introduced.length })}
                      </li>
                    ))}
                  </ul>
                ) : null}
              </section>
            ) : null}

            {outcome && !outcome.applied && outcome.reason === 'write-failed' ? (
              <div role="alert" className="lf-transform__error">
                <p>{t('transform.writeFailed', { path: outcome.path })}</p>
                {outcome.message ? <p><InlineCode text={outcome.message} /></p> : null}
                <p>
                  {outcome.restored
                    ? t('transform.writeRestored')
                    : t('transform.writeUnrestored', { paths: outcome.unrestored.join(', ') })}
                </p>
              </div>
            ) : null}
            {outcome && !outcome.applied && outcome.reason !== 'write-failed' ? (
              <p role="alert" className="lf-transform__error">
                {outcome.message ?? t(`transform.applyRefused.${outcome.reason}`, { path: outcome.path ?? '' })}
              </p>
            ) : null}

            <div className="lf-transform__actions">
              <Button variant="secondary" onPress={store.close}>{t('common.close')}</Button>
              <Button
                variant="secondary"
                isDisabled={!plan || !client || status !== 'planned'}
                onPress={() => { if (client) void store.runCheck(client).catch(() => undefined); }}
              >
                {t('transform.check')}
              </Button>
              {canApplyAnyway ? (
                <Button
                  variant="secondary"
                  isDisabled={!client || status !== 'planned'}
                  onPress={() => { if (client) void store.apply(client); }}
                >
                  {t('transform.applyInconclusive')}
                </Button>
              ) : null}
              <Button
                variant="primary"
                isDisabled={!canApply || !client || status !== 'planned'}
                onPress={() => { if (client) void store.apply(client); }}
              >
                {t('transform.apply')}
              </Button>
            </div>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
