// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Export Diagnostic Report: the report, shown in full before it leaves the dialog.
 *
 * The user sees exactly what will be copied or saved, chooses whether full paths are included
 * (they are not by default), and decides where it goes. Nothing is uploaded.
 */

import { useEffect, useMemo, useState } from 'react';
import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { X as CloseIcon } from 'lucide-react';

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { saveDiagnosticReport } from '../bridge/system.js';
import { Button, Checkbox } from '../design-system/primitives/index.js';
import '../design-system/primitives/Dialog.css';
import './DiagnosticsDialog.css';
import { useDiagnosticsUiStore } from './diagnosticsStore.js';
import { buildDiagnosticReport, gatherDiagnostics, type DiagnosticInputs } from './report.js';

export function DiagnosticsDialog(): React.ReactElement {
  const { t } = useTranslation();
  const open = useDiagnosticsUiStore((store) => store.open);
  const close = useDiagnosticsUiStore((store) => store.close);

  return (
    <ModalOverlay
      isOpen={open}
      onOpenChange={(isOpen) => {
        if (!isOpen) close();
      }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-diagnostics__modal">
        <AriaDialog aria-label={t('diagnostics.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('diagnostics.title')}
            </Heading>
            <AriaButton className="lf-dialog__close" onPress={close} aria-label={t('common.close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>
          {/* Mounted only while open, so every opening starts from a fresh report. */}
          {open && <DiagnosticsBody onClose={close} />}
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

interface Gathered {
  inputs: DiagnosticInputs;
  at: number;
}

function DiagnosticsBody({ onClose }: { onClose: () => void }): React.ReactElement {
  const { t } = useTranslation();
  const [gathered, setGathered] = useState<Gathered | null>(null);
  const [includePaths, setIncludePaths] = useState(false);
  const [status, setStatus] = useState<string | null>(null);

  useEffect(() => {
    let current = true;
    void gatherDiagnostics(getCurrentBridgeClient()).then((inputs) => {
      if (current) setGathered({ inputs, at: Date.now() });
    });
    return () => {
      current = false;
    };
  }, []);

  const text = useMemo(
    () =>
      gathered
        ? buildDiagnosticReport(gathered.inputs, { includePaths, now: gathered.at })
        : null,
    [gathered, includePaths],
  );

  const copy = async (): Promise<void> => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setStatus(t('diagnostics.copied'));
    } catch (error) {
      setStatus(t('diagnostics.failed', { reason: String(error) }));
    }
  };

  const save = async (): Promise<void> => {
    if (!text) return;
    try {
      const name = await saveDiagnosticReport(text);
      if (name) setStatus(t('diagnostics.saved', { name }));
    } catch (error) {
      setStatus(t('diagnostics.failed', { reason: String(error) }));
    }
  };

  return (
    <>
      <div className="lf-dialog__body">
        <p>{t('diagnostics.intro')}</p>
        <Checkbox
          label={t('diagnostics.includePaths')}
          isSelected={includePaths}
          onChange={setIncludePaths}
        />
        <pre className="lf-diagnostics__preview" aria-label={t('diagnostics.preview')} tabIndex={0}>
          {text ?? t('diagnostics.gathering')}
        </pre>
        <p className="lf-diagnostics__status" aria-live="polite">
          {status}
        </p>
      </div>
      <div className="lf-diagnostics__actions">
        <Button onPress={() => void copy()} isDisabled={!text}>
          {t('diagnostics.copy')}
        </Button>
        <Button variant="primary" onPress={() => void save()} isDisabled={!text}>
          {t('diagnostics.save')}
        </Button>
        <Button onPress={onClose}>{t('common.close')}</Button>
      </div>
    </>
  );
}
