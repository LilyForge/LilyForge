// SPDX-License-Identifier: GPL-3.0-or-later

/** Compact task-oriented insertion surface populated only from snippet DTO data. */

import { useEffect, useMemo, useState } from 'react';
import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { snippetListResult } from '@lilyforge/lilybridge-client';
import { X as CloseIcon } from 'lucide-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button, Select } from '../design-system/primitives/index.js';
import '../design-system/primitives/Dialog.css';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import { snippetDisplayWindow, useSnippetStore } from '../stores/snippetStore.js';
import { insertSnippetBody } from './insertSnippet.js';
import './QuickInsertDialog.css';

const GROUPS: snippetListResult.QuickInsertGroupDto[] = [
  'articulations-dynamics', 'spanners', 'structure', 'text', 'contexts-voices', 'layout-overrides',
];

export function QuickInsertDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useSnippetStore((store) => store.quickInsertOpen);
  const close = useSnippetStore((store) => store.closeQuickInsert);
  const load = useSnippetStore((store) => store.load);
  const definitions = useSnippetStore((store) => store.list.snippets);
  const [group, setGroup] = useState<snippetListResult.QuickInsertGroupDto>('articulations-dynamics');
  const [notice, setNotice] = useState<string | null>(null);

  useEffect(() => {
    if (isOpen && client) void load(client).catch(() => undefined);
  }, [isOpen, client, load]);

  const snippets = useMemo(() => definitions.filter((definition) =>
    definition.effective && definition.snippet.enabled && definition.snippet['quick-insert'].includes(group)),
  [definitions, group]);
  const snippetWindow = useMemo(() => snippetDisplayWindow(snippets), [snippets]);

  return (
    <ModalOverlay isOpen={isOpen} onOpenChange={(open) => { if (!open) close(); }} isDismissable className="lf-dialog__overlay">
      <Modal className="lf-dialog__modal lf-quick-insert__modal">
        <AriaDialog aria-label={t('snippets.quickInsert')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">{t('snippets.quickInsert')}</Heading>
            <AriaButton className="lf-dialog__close" onPress={close} aria-label={t('common.close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>
          <div className="lf-quick-insert">
            <Select
              label={t('snippets.quickGroups')}
              items={GROUPS.map((id) => ({ id, label: t(`snippets.groups.${id}`) }))}
              value={group}
              onChange={(key) => { setGroup(String(key) as snippetListResult.QuickInsertGroupDto); }}
            />
            <div className="lf-quick-insert__grid">
              {snippetWindow.shown.map(({ snippet, scope }) => (
                <article key={`${scope}:${snippet.id}`}>
                  <h3>{snippet.title}</h3><p>{snippet.description}</p><code>{snippet.body}</code>
                  <div>
                    <Button size="sm" variant="primary" onPress={() => {
                      if (insertSnippetBody(snippet.body)) { close(); } else { setNotice(t('snippets.noEditor')); }
                    }}>{t('snippets.insert')}</Button>
                    {snippet['follow-up'] ? <Button size="sm" variant="secondary" onPress={() => {
                      close();
                      focusWorkbenchPanel(snippet['follow-up'] === 'catalog' ? 'catalog' : 'grobInspector');
                    }}>{t(`snippets.followUp.${snippet['follow-up']}`)}</Button> : null}
                  </div>
                </article>
              ))}
            </div>
            {snippetWindow.hidden > 0 ? (
              <p role="status">{t('snippets.quickTruncated', { shown: snippetWindow.shown.length, total: snippets.length })}</p>
            ) : null}
            {notice ? <p role="status">{notice}</p> : null}
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
