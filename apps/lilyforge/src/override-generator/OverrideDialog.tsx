// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Override Generator: collects intent, shows
 * the exact proposal `trace/propose` generated, and — only on explicit confirmation — applies its
 * `edits` through `applyProposal.ts`. This component never constructs, concatenates or edits a
 * string of LilyPond syntax itself (ADR-0004's own closing line); every value shown here is
 * exactly what the backend returned.
 */

import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ModalOverlay, Modal, Dialog as AriaDialog, Heading } from 'react-aria-components';
import type { grobInspectResult, tracePropose, traceProposeResult } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { useLspClient } from '../editor/lsp/LspClientContext.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useActiveSourceUri } from '../editor/sync/activeSourceUri.js';
import { Button } from '../design-system/primitives/index.js';
import { log } from '../log.js';
import { DialogCloseButton } from '../design-system/primitives/Dialog.js';
import '../design-system/primitives/Dialog.css';
import { proposeOverride, verifyOverride } from '../trace/traceActions.js';
import { applyProposal } from './applyProposal.js';
import { OverrideIntentForm, type OverrideIntentFormState } from './intent/OverrideIntentForm.js';
import { resolveIntentForm } from './intent/resolveIntentForm.js';
import { DiffView } from './diff/DiffView.js';
import { VerificationStatus } from './verify/VerificationStatus.js';
import { verificationAllowsDefaultApply } from './verify/verificationAllowsDefaultApply.js';
import './OverrideDialog.css';

/** Mounted only while the dialog should be shown — the caller is expected to pass a fresh `key`
 * (the property path, say) when opening it for a *different* target, so this component's own
 * `formState`/`proposal`/`status` never leak between unrelated overrides; there is no internal
 * `isOpen` toggle to reset around. */
export interface OverrideDialogProps {
  onClose: () => void;
  buildId: string;
  grob: grobInspectResult.GrobIdDto;
  propertyPath: readonly string[];
}

type Status = 'draft' | 'busy' | 'proposed';

const DEFAULT_FORM_STATE: OverrideIntentFormState = {
  valueKind: 'symbol',
  rawValue: '',
  intent: 'single-object',
};

export function OverrideDialog({
  onClose,
  buildId,
  grob,
  propertyPath,
}: OverrideDialogProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const lsp = useLspClient();
  const root = useProjectStore((store) => store.project?.root);
  const activeGroupId = useTabsStore((store) => store.activeGroupId);
  const sourceUri = useActiveSourceUri();

  const [formState, setFormState] = useState<OverrideIntentFormState>(DEFAULT_FORM_STATE);
  const [proposal, setProposal] = useState<traceProposeResult.OverrideProposalDto | null>(null);
  const [status, setStatus] = useState<Status>('draft');
  const [errorKey, setErrorKey] = useState<string | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [verifyErrorKey, setVerifyErrorKey] = useState<string | null>(null);
  const verificationRef = useRef<HTMLDivElement>(null);

  // A verification rebuilds the score — seconds, not a click's worth of time — and its answer
  // lands under the diff, usually below the dialog's fold. Bring it into view when it starts and
  // when it ends, or the button appears to do nothing.
  useEffect(() => {
    verificationRef.current?.scrollIntoView({ block: 'nearest' });
  }, [verifying]);

  const buildRequest = (sourceRevision?: number): tracePropose.OverrideRequestDto => {
    const { desiredValue, intent } = resolveIntentForm(formState);
    return {
      grob,
      'property-path': [...propertyPath],
      'desired-value': desiredValue,
      intent,
      ...(sourceRevision === undefined ? {} : { 'source-revision': sourceRevision }),
    };
  };

  const handlePropose = async (): Promise<void> => {
    if (!client || !sourceUri) {
      return;
    }
    setStatus('busy');
    setErrorKey(null);
    const result = await proposeOverride(client, buildId, sourceUri, buildRequest());
    if (!result) {
      setErrorKey('overrideGenerator.proposeFailed');
      setStatus('draft');
      return;
    }
    setProposal(result);
    setStatus('proposed');
  };

  const handleVerify = async (): Promise<void> => {
    if (!client || !sourceUri || !proposal) {
      return;
    }
    setStatus('busy');
    setVerifying(true);
    setVerifyErrorKey(null);
    try {
      // `entry`/`profile` are omitted — `None` selects the project's own default entry point and
      // profile (`crate::handlers::prepare_build`'s own documented convention), matching this
      // dialog's own scope: it recompiles whichever build already produced `buildId`'s manifest,
      // not a caller-chosen alternative target.
      const result = await verifyOverride(
        client,
        buildId,
        sourceUri,
        buildRequest(proposal['source-revision']),
      );
      if (result) {
        setProposal(result);
      } else {
        setVerifyErrorKey('overrideGenerator.verifyFailed');
      }
    } catch (error: unknown) {
      log.warn('override', 'the verification request failed', error);
      setVerifyErrorKey('overrideGenerator.verifyFailed');
    } finally {
      setVerifying(false);
      setStatus('proposed');
    }
  };

  const handleApply = async (): Promise<void> => {
    if (!client || !lsp || !root || !activeGroupId || !proposal) {
      return;
    }
    setStatus('busy');
    try {
      const applied = await applyProposal(client, lsp, root, activeGroupId, proposal);
      if (applied) onClose();
      else setErrorKey('overrideGenerator.applyFailed');
    } catch {
      setErrorKey('overrideGenerator.applyFailed');
    } finally {
      setStatus('proposed');
    }
  };

  const canApplyDefault = proposal ? verificationAllowsDefaultApply(proposal.verification) : false;

  return (
    <ModalOverlay
      className="lf-dialog__overlay"
      isOpen
      isDismissable
      onOpenChange={(open) => {
        if (!open) {
          onClose();
        }
      }}
    >
      <Modal className="lf-dialog__modal">
        <AriaDialog className="lf-dialog lf-override-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('overrideGenerator.title')}
            </Heading>
            <DialogCloseButton onPress={() => { onClose(); }} />
          </div>
          <div className="lf-dialog__body">
            <p className="lf-override-dialog__target">
              {propertyPath.join('.')} · {grob['grob-type']}
            </p>

            <OverrideIntentForm state={formState} onChange={setFormState} />

            {errorKey && <p className="lf-override-dialog__error">{t(errorKey)}</p>}

            <div className="lf-override-dialog__actions">
              {/* Secondary/dismiss action first, primary action last — the same
                  ordering `design-system`'s `ConfirmDialog`/`NewProjectWizardDialog` already use,
                  and the primary action is now visually primary, not the default secondary style
                  every `<Button>` renders as when `variant` is left unspecified. */}
              <Button variant="secondary" onPress={onClose}>
                {t('common.close')}
              </Button>
              <Button
                variant="primary"
                onPress={() => {
                  void handlePropose();
                }}
                isDisabled={status === 'busy' || !client || !sourceUri}
              >
                {t('overrideGenerator.propose')}
              </Button>
            </div>

            {proposal && (
              <div className="lf-override-dialog__proposal">
                <h4>{t('overrideGenerator.diffTitle')}</h4>
                <p className="lf-override-dialog__rationale">{proposal.rationale}</p>
                <DiffView diff={proposal.diff} />

                <div ref={verificationRef} aria-live="polite">
                  {verifying ? (
                    <p className="lf-verification-status">{t('overrideGenerator.verifying')}</p>
                  ) : (
                    <VerificationStatus verification={proposal.verification} />
                  )}
                  {verifyErrorKey && (
                    <p className="lf-override-dialog__error">{t(verifyErrorKey)}</p>
                  )}
                </div>

                <div className="lf-override-dialog__actions">
                  <Button
                    onPress={() => {
                      void handleVerify();
                    }}
                    isDisabled={status === 'busy'}
                  >
                    {t('overrideGenerator.verify')}
                  </Button>
                  <Button
                    onPress={() => {
                      void handleApply();
                    }}
                    isDisabled={status === 'busy' || !canApplyDefault}
                  >
                    {t('overrideGenerator.apply')}
                  </Button>
                  {!canApplyDefault && (
                    <Button
                      variant="secondary"
                      onPress={() => {
                        void handleApply();
                      }}
                      isDisabled={status === 'busy'}
                    >
                      {t('overrideGenerator.applyAnyway')}
                    </Button>
                  )}
                </div>
              </div>
            )}
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
