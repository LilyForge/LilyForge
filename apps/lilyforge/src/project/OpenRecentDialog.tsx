// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * `Project: Open Recent`: every project
 * `RecentProjects::record` has ever recorded, fetched fresh from `project/recent` each time this
 * opens — never cached client-side, since the list can change between one palette invocation and
 * the next (another window, a pruned-vanished-directory entry). Picking an entry goes through the
 * same `requestOpenProject` every other trigger uses, so the unsaved-changes confirmation applies
 * here exactly as it does to the empty-state buttons and the `Project: Open Folder`/`Open File`
 * commands.
 */

import { openRecentUi, useOpenRecentUi } from './openRecentUi.js';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Dialog as AriaDialog, Heading, Modal, ModalOverlay, Button as AriaButton } from 'react-aria-components';
import type { projectRecent } from '@lilyforge/lilybridge-client';
import { useBridgeClient } from '../bridge/BridgeContext.js';
import { requestOpenProject } from './projectLifecycle.js';
import { log } from '../log.js';
import { DialogCloseButton } from '../design-system/primitives/Dialog.js';
import '../design-system/primitives/Dialog.css';
import './OpenRecentDialog.css';

export function OpenRecentDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const isOpen = useOpenRecentUi();
  const [entries, setEntries] = useState<readonly projectRecent.RecentProjectDto[]>([]);

  useEffect(() => {
    if (!isOpen || !bridgeClient) {
      return;
    }
    bridgeClient
      .request<undefined, projectRecent.RecentProjectsDto>('project/recent', undefined)
      .then((result) => { setEntries(result.entries); })
      .catch((error: unknown) => {
        log.error('project-lifecycle', 'could not list recent projects', error);
      });
  }, [isOpen, bridgeClient]);

  return (
    <ModalOverlay
      className="lf-dialog__overlay"
      isOpen={isOpen}
      isDismissable
      onOpenChange={(open) => {
        if (!open) {
          openRecentUi.close();
        }
      }}
    >
      <Modal className="lf-dialog__modal">
        <AriaDialog className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">
              {t('project.openRecent.title')}
            </Heading>
            <DialogCloseButton onPress={() => { openRecentUi.close(); }} />
          </div>
          <div className="lf-dialog__body">
            {entries.length === 0 ? (
              <p>{t('project.openRecent.empty')}</p>
            ) : (
              <ul className="lf-open-recent__list">
                {entries.map((entry) => (
                  <li key={entry.root}>
                    <AriaButton
                      className="lf-open-recent__item"
                      onPress={() => {
                        openRecentUi.close();
                        if (bridgeClient) {
                          requestOpenProject(bridgeClient, entry.root);
                        }
                      }}
                    >
                      {entry.root}
                    </AriaButton>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
