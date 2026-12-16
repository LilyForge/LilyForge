// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';
import { Button, Dialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type {
  projectReadFileResult,
  recoveryReadResult,
  recoveryResetLocalStatePreview,
  recoveryResetLocalStateResult,
  recoveryStatus,
} from '@lilyforge/lilybridge-client';
import type { BridgeClient } from '../bridge/client.js';
import { pickRecoveryExportPath } from '../bridge/dialog.js';
import { relaunchInSafeMode, requestNativeClose } from '../bridge/windowLifecycle.js';
import { openRecoveredBuffer } from '../editor/sync/fileSync.js';
import { getCurrentLspClient } from '../editor/lsp/currentLspClient.js';
import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useNotificationsStore } from '../stores/notificationsStore.js';
import { log } from '../log.js';
import './RecoveryCenter.css';

export interface RecoveryCenterProps {
  client: BridgeClient | undefined;
  ready?: boolean;
}

/** Explicit, non-destructive recovery surface shown before a user can mistake recovered text for
 * a saved project file. Every mutation is one typed bridge request; disk classification remains
 * the Rust service's answer. */
export function RecoveryCenter({ client, ready = true }: RecoveryCenterProps): React.JSX.Element | null {
  const { t } = useTranslation();
  const [status, setStatus] = useState<recoveryStatus.RecoveryStatusDto | null>(null);
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [pendingDiscard, setPendingDiscard] = useState<string | null>(null);
  const [resetPreview, setResetPreview] = useState<
    recoveryResetLocalStatePreview.LocalStateResetPreviewDto | null
  >(null);
  const [comparing, setComparing] = useState<{
    id: string;
    recovered: string;
    disk: string | null;
  } | null>(null);

  const refresh = useCallback(async () => {
    if (!client || !ready) {
      return;
    }
    const next = await client.request<undefined, recoveryStatus.RecoveryStatusDto>(
      'recovery/status',
      undefined,
    );
    setStatus(next);
    if (
      next.entries.length > 0 ||
      next['previous-exit'] === 'unclean' ||
      next['safe-mode'] ||
      next['suggest-safe-mode'] ||
      Boolean(next['protection-error'])
    ) {
      setOpen(true);
    }
  }, [client, ready]);

  useEffect(() => {
    const timeout = window.setTimeout(() => {
      void refresh().catch((error: unknown) => {
        log.error('recovery', 'could not inspect recovery status', error);
      });
    }, 0);
    return () => { window.clearTimeout(timeout); };
  }, [refresh]);

  if (!client || !ready || !status) {
    return null;
  }

  const run = (id: string, operation: () => Promise<void>): void => {
    setBusy(id);
    void operation()
      .then(refresh)
      .catch((error: unknown) => {
        log.error('recovery', 'recovery action failed', error);
        useNotificationsStore.getState().push({
          level: 'error',
          title: t('recovery.actionFailed'),
          message: String(error),
        });
      })
      .finally(() => { setBusy(null); });
  };

  const restore = async (entry: recoveryStatus.RecoveryEntryDto): Promise<void> => {
    const currentRoot = useProjectStore.getState().project?.root;
    const lsp = getCurrentLspClient();
    if (currentRoot !== entry['project-root'] || !lsp) {
      throw new Error(t('recovery.openProjectFirst'));
    }
    const result = await client.request<{ id: string }, recoveryReadResult.RecoveryReadResultDto>(
      'recovery/read',
      { id: entry.id },
    );
    await openRecoveredBuffer(
      result,
      useTabsStore.getState().activeGroupId,
      client,
      lsp,
    );
    await client.request('recovery/mark-restored', { id: entry.id });
  };

  /** Load recovered and disk text for one entry side by side ("the recovered and disk
   * versions through diff/side-by-side comparison where practical"). Read-only, on demand, one
   * entry at a time — nothing is fetched until the user asks, and closing the comparison discards
   * it, so a large protected buffer is never rendered or held longer than the user chose. */
  const compare = async (entry: recoveryStatus.RecoveryEntryDto): Promise<void> => {
    const result = await client.request<{ id: string }, recoveryReadResult.RecoveryReadResultDto>(
      'recovery/read',
      { id: entry.id },
    );
    const currentRoot = useProjectStore.getState().project?.root;
    let disk: string | null = null;
    if (currentRoot === entry['project-root']) {
      try {
        const diskResult = await client.request<
          { path: string },
          projectReadFileResult.ReadFileResultDto
        >('project/read-file', { path: entry.path });
        disk = diskResult.content;
      } catch (error: unknown) {
        log.warn('recovery', `could not read ${entry.path} on disk for comparison`, error);
      }
    }
    setComparing({ id: entry.id, recovered: result.text, disk });
  };

  const exportCopy = async (entry: recoveryStatus.RecoveryEntryDto): Promise<void> => {
    const target = await pickRecoveryExportPath(`recovered-${entry.path.split('/').at(-1) ?? 'score.ly'}`);
    if (target) {
      await client.request('recovery/export', { id: entry.id, path: target });
    }
  };

  const relationshipLabel = (
    relationship: recoveryStatus.RecoveryEntryDto['disk-relationship'],
  ): string => {
    switch (relationship) {
      case 'unchanged': return t('recovery.relationship.unchanged');
      case 'changed': return t('recovery.relationship.changed');
      case 'missing': return t('recovery.relationship.missing');
      case 'inaccessible': return t('recovery.relationship.inaccessible');
    }
  };

  const resetResourceLabel = (resource: string): string => {
    switch (resource) {
      case 'settings': return t('recovery.reset.resources.settings');
      case 'recent-projects': return t('recovery.reset.resources.recentProjects');
      case 'trusted-projects': return t('recovery.reset.resources.trustedProjects');
      case 'cache': return t('recovery.reset.resources.cache');
      default: return resource;
    }
  };

  const startInSafeMode = async (): Promise<void> => {
    await relaunchInSafeMode();
    // Triggers this same window's ordinary native-close-request handler (`app.tsx`), which
    // performs the bounded flush/save/mark-clean-shutdown sequence before actually closing — the
    // identical path an explicit Quit takes. Nothing recovery-specific needs repeating here.
    await requestNativeClose();
  };

  const previewReset = async (): Promise<void> => {
    const preview = await client.request<
      undefined,
      recoveryResetLocalStatePreview.LocalStateResetPreviewDto
    >('recovery/reset-local-state-preview', undefined);
    setResetPreview(preview);
  };

  const confirmReset = async (): Promise<void> => {
    const result = await client.request<
      undefined,
      recoveryResetLocalStateResult.LocalStateResetResultDto
    >('recovery/reset-local-state', undefined);
    if (result.failures.length > 0) {
      throw new Error(result.failures.join('\n'));
    }
    setResetPreview(null);
    useNotificationsStore.getState().push({
      level: 'info',
      title: t('recovery.reset.completeTitle'),
      message: t('recovery.reset.restartRequired'),
    });
  };

  return (
    <ModalOverlay
      className="lf-recovery__overlay"
      isOpen={open}
      isDismissable={status.entries.length === 0}
      onOpenChange={setOpen}
    >
      <Modal className="lf-recovery__modal">
        <Dialog aria-label={t('recovery.title')} className="lf-recovery">
          <header className="lf-recovery__header">
            <Heading slot="title">{t('recovery.title')}</Heading>
            <p>{t('recovery.explanation')}</p>
          </header>
          {status['protection-error'] ? (
            <div role="alert" className="lf-recovery__warning">
              {t('recovery.protectionError', { error: status['protection-error'] })}
            </div>
          ) : null}
          {status['safe-mode'] ? (
            <div role="status" className="lf-recovery__warning">
              {t('recovery.safeModeActive')}
            </div>
          ) : null}
          {status['suggest-safe-mode'] ? (
            <div role="alert" className="lf-recovery__warning lf-recovery__safe-mode-suggestion">
              <p>
                {t('recovery.suggestSafeMode', {
                  count: status['consecutive-unclean-starts'],
                })}
              </p>
              <Button
                isDisabled={busy !== null}
                onPress={() => { run('start-in-safe-mode', startInSafeMode); }}
              >
                {t('recovery.startInSafeMode')}
              </Button>
            </div>
          ) : null}
          {status.entries.length === 0 ? (
            <p>{t('recovery.noEntries')}</p>
          ) : (
            <ul className="lf-recovery__list" aria-label={t('recovery.entries')}>
              {status.entries.map((entry) => (
                <li key={entry.id} className="lf-recovery__entry">
                  <div>
                    <strong>{entry.path}</strong>
                    <span>{entry['project-root']}</span>
                    <span>
                      {relationshipLabel(entry['disk-relationship'])} ·{' '}
                      {new Date(entry['captured-unix-ms']).toLocaleString()}
                    </span>
                  </div>
                  <div className="lf-recovery__actions">
                    <Button
                      isDisabled={busy !== null}
                      onPress={() => { run(entry.id, () => restore(entry)); }}
                    >
                      {t('recovery.restore')}
                    </Button>
                    <Button isDisabled={busy !== null} onPress={() => { run(entry.id, () => exportCopy(entry)); }}>
                      {t('recovery.export')}
                    </Button>
                    <Button
                      isDisabled={busy !== null}
                      onPress={() => {
                        if (comparing?.id === entry.id) {
                          setComparing(null);
                        } else {
                          run(entry.id, () => compare(entry));
                        }
                      }}
                    >
                      {comparing?.id === entry.id ? t('recovery.compareClose') : t('recovery.compareOpen')}
                    </Button>
                    <Button
                      isDisabled={busy !== null}
                      onPress={() => { run(entry.id, () => client.request('recovery/defer', { id: entry.id })); }}
                    >
                      {t('recovery.defer')}
                    </Button>
                    {pendingDiscard === entry.id ? (
                      <Button
                        isDisabled={busy !== null}
                        onPress={() => {
                          setPendingDiscard(null);
                          run(entry.id, () => client.request('recovery/discard', { id: entry.id }));
                        }}
                      >
                        {t('recovery.confirmDiscard')}
                      </Button>
                    ) : (
                      <Button isDisabled={busy !== null} onPress={() => { setPendingDiscard(entry.id); }}>
                        {t('recovery.discard')}
                      </Button>
                    )}
                  </div>
                  {comparing?.id === entry.id ? (
                    <div className="lf-recovery__compare" aria-label={t('recovery.compareLabel')}>
                      <div className="lf-recovery__compare-pane">
                        <Heading level={4}>{t('recovery.compareRecovered')}</Heading>
                        <pre>{comparing.recovered}</pre>
                      </div>
                      <div className="lf-recovery__compare-pane">
                        <Heading level={4}>{t('recovery.compareDisk')}</Heading>
                        {comparing.disk === null ? (
                          <p>{t('recovery.compareDiskUnavailable')}</p>
                        ) : (
                          <pre>{comparing.disk}</pre>
                        )}
                      </div>
                    </div>
                  ) : null}
                </li>
              ))}
            </ul>
          )}
          {resetPreview ? (
            <section className="lf-recovery__reset" aria-labelledby="recovery-reset-title">
              <Heading id="recovery-reset-title" level={3}>{t('recovery.reset.previewTitle')}</Heading>
              <p>{t('recovery.reset.previewExplanation')}</p>
              {resetPreview.items.length === 0 ? (
                <p>{t('recovery.reset.nothing')}</p>
              ) : (
                <ul>
                  {resetPreview.items.map((item) => (
                    <li key={item.path}>
                      <strong>{resetResourceLabel(item.resource)}</strong>
                      <code>{item.path}</code>
                    </li>
                  ))}
                </ul>
              )}
              <p>{t('recovery.reset.preserved')}</p>
              <div className="lf-recovery__actions">
                <Button isDisabled={busy !== null} onPress={() => { setResetPreview(null); }}>
                  {t('recovery.reset.cancel')}
                </Button>
                <Button
                  isDisabled={busy !== null || resetPreview.items.length === 0}
                  onPress={() => { run('local-state-reset', confirmReset); }}
                >
                  {t('recovery.reset.confirm')}
                </Button>
              </div>
            </section>
          ) : null}
          <footer className="lf-recovery__footer">
            <code>lilyforge-desktop --safe-mode</code>
            <Button
              isDisabled={busy !== null}
              onPress={() => { run('local-state-reset-preview', previewReset); }}
            >
              {t('recovery.reset.open')}
            </Button>
            <Button isDisabled={busy !== null} onPress={() => { setOpen(false); }}>
              {t('recovery.close')}
            </Button>
          </footer>
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
