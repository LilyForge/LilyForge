// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Check for Updates: what is installed, what is on offer, and the install the user starts.
 *
 * Nothing is downloaded until the user presses Install, the download can be cancelled, and the
 * running application is never replaced behind the user's back: after an install the dialog asks
 * them to restart, which goes through the normal shutdown so open work is saved first.
 */

import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { X as CloseIcon } from 'lucide-react';

import { Button } from '../design-system/primitives/index.js';
import '../design-system/primitives/Dialog.css';
import './UpdateDialog.css';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useUpdateStore, type UpdatePhase } from './updateStore.js';

function megabytes(bytes: number): string {
  return (bytes / (1024 * 1024)).toFixed(1);
}

export function UpdateDialog(): React.ReactElement {
  const { t } = useTranslation();
  const open = useUpdateStore((store) => store.open);
  const phase = useUpdateStore((store) => store.phase);
  const { check, install, cancel, close } = useUpdateStore.getState();
  const channel = useSettingsStore((store) => store.settings?.value.updates?.channel) ?? 'stable';

  return (
    <ModalOverlay
      isOpen={open}
      onOpenChange={(isOpen) => {
        if (!isOpen) close();
      }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal">
        <AriaDialog aria-label={t('updates.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('updates.title')}
            </Heading>
            <AriaButton className="lf-dialog__close" onPress={close} aria-label={t('common.close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>
          <div className="lf-dialog__body" aria-live="polite">
            <PhaseBody phase={phase} megabytes={megabytes} />
          </div>
          <div className="lf-update-dialog__actions">
            {(phase.kind === 'current' || (phase.kind === 'failed' && !phase.offer)) && (
              <Button onPress={() => void check(channel)}>{t('updates.checkAgain')}</Button>
            )}
            {(phase.kind === 'offer' || (phase.kind === 'failed' && phase.offer)) && (
              <Button variant="primary" onPress={() => void install()}>
                {t('updates.install')}
              </Button>
            )}
            {phase.kind === 'downloading' && !phase.progress?.installing && (
              <Button onPress={() => void cancel()}>{t('common.cancel')}</Button>
            )}
            <Button onPress={close}>{t('common.close')}</Button>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

function PhaseBody({
  phase,
  megabytes: size,
}: {
  phase: UpdatePhase;
  megabytes: (bytes: number) => string;
}): React.ReactElement | null {
  const { t } = useTranslation();
  switch (phase.kind) {
    case 'idle':
      return null;
    case 'checking':
      return <p>{t('updates.checking')}</p>;
    case 'current':
      return <p>{t('updates.current')}</p>;
    case 'offer':
      return (
        <>
          <p>
            {t('updates.offer', {
              version: phase.offer.version,
              current: phase.offer.currentVersion,
              channel:
                phase.offer.channel === 'beta'
                  ? t('updates.channels.beta')
                  : t('updates.channels.stable'),
            })}
          </p>
          {phase.offer.date && <p>{t('updates.published', { date: phase.offer.date })}</p>}
          {phase.offer.notes && <pre className="lf-update-notes">{phase.offer.notes}</pre>}
          <p>{t('updates.signed')}</p>
        </>
      );
    case 'downloading':
      if (phase.progress?.installing) {
        return <p>{t('updates.installing')}</p>;
      }
      return (
        <p>
          {phase.progress?.total
            ? t('updates.downloadingOf', {
                done: size(phase.progress.downloaded),
                total: size(phase.progress.total),
              })
            : t('updates.downloading', { done: size(phase.progress?.downloaded ?? 0) })}
        </p>
      );
    case 'installed':
      return <p>{t('updates.installed', { version: phase.offer.version })}</p>;
    case 'failed':
      return (
        <>
          <p>{t(phase.offer ? 'updates.installFailed' : 'updates.checkFailed')}</p>
          <pre className="lf-update-notes">{phase.message}</pre>
          {phase.offer && <p>{t('updates.unchanged')}</p>}
        </>
      );
  }
}
