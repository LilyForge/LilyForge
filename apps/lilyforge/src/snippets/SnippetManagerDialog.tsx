// SPDX-License-Identifier: GPL-3.0-or-later

/** Snippet Manager for all four precedence scopes. */

import { useEffect, useMemo, useState } from 'react';
import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { snippetList, snippetListResult, snippetValidateResult } from '@lilyforge/lilybridge-client';
import { X as CloseIcon } from 'lucide-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickSnippetExportPath, pickSnippetImportPath } from '../bridge/dialog.js';
import { Button, Checkbox, Input, Select, TextArea } from '../design-system/primitives/index.js';
import i18next from '../i18n/index.js';
import '../design-system/primitives/Dialog.css';
import {
  snippetDisplayWindow,
  useSnippetStore,
  type SnippetDefinition,
  type SnippetDraft,
  type SnippetScope,
} from '../stores/snippetStore.js';
import './SnippetManagerDialog.css';

const EDITABLE_SCOPES: SnippetScope[] = ['user', 'workspace', 'project'];
const MODES: snippetListResult.SnippetModeDto[] = [
  'music', 'markup', 'lyrics', 'chordmode', 'scheme', 'top-level',
];
const GROUPS: snippetListResult.QuickInsertGroupDto[] = [
  'articulations-dynamics', 'spanners', 'structure', 'text', 'contexts-voices', 'layout-overrides',
];

function blankSnippet(): SnippetDraft {
  return {
    id: 'new-snippet',
    title: i18next.t('snippets.newTitle'),
    description: i18next.t('snippets.newDescription'),
    tags: [],
    body: '${1:c4}$0',
    modes: ['music'],
    'lilypond-version': null,
    enabled: true,
    'quick-insert': [],
    'follow-up': null,
  };
}

export function SnippetManagerDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const isOpen = useSnippetStore((store) => store.managerOpen);
  const close = useSnippetStore((store) => store.closeManager);
  const status = useSnippetStore((store) => store.status);
  const list = useSnippetStore((store) => store.list);
  const error = useSnippetStore((store) => store.error);
  const load = useSnippetStore((store) => store.load);
  const validate = useSnippetStore((store) => store.validate);
  const mutate = useSnippetStore((store) => store.mutate);
  const [query, setQuery] = useState('');
  const [tagFilter, setTagFilter] = useState('');
  const [versionFilter, setVersionFilter] = useState('');
  const [scopeFilter, setScopeFilter] = useState('all');
  const [modeFilter, setModeFilter] = useState('all');
  const [selected, setSelected] = useState<SnippetDefinition | null>(null);
  const [draft, setDraft] = useState<SnippetDraft>(blankSnippet);
  const [targetScope, setTargetScope] = useState<SnippetScope>('project');
  const [originalId, setOriginalId] = useState<string | null>(null);
  const [originalScope, setOriginalScope] = useState<SnippetScope | null>(null);
  const [validation, setValidation] = useState<snippetValidateResult.SnippetValidateResultDto | null>(null);

  const filters = useMemo<snippetList.SnippetListParamsDto>(() => ({
    text: query || null,
    tag: tagFilter || null,
    scope: scopeFilter === 'all' ? null : scopeFilter as SnippetScope,
    mode: modeFilter === 'all' ? null : modeFilter as snippetList.SnippetModeDto,
    'lilypond-version': versionFilter || null,
    'include-disabled': true,
    'include-shadowed': true,
  }), [query, tagFilter, scopeFilter, modeFilter, versionFilter]);

  useEffect(() => {
    if (!isOpen || !client) return;
    const timer = window.setTimeout(() => { void load(client, filters).catch(() => undefined); }, 150);
    return () => { window.clearTimeout(timer); };
  }, [isOpen, client, filters, load]);

  useEffect(() => {
    if (!isOpen || !client) return;
    const timer = window.setTimeout(() => {
      void validate(client, draft).then(setValidation).catch(() => { setValidation(null); });
    }, 150);
    return () => { window.clearTimeout(timer); };
  }, [isOpen, client, draft, validate]);

  const listWindow = useMemo(() => snippetDisplayWindow(list.snippets), [list.snippets]);

  const selectDefinition = (definition: SnippetDefinition): void => {
    setSelected(definition);
    setDraft({ ...definition.snippet });
    setTargetScope(definition.scope === 'builtin' ? 'project' : definition.scope);
    setOriginalId(definition.scope === 'builtin' ? null : definition.snippet.id);
    setOriginalScope(definition.scope === 'builtin' ? null : definition.scope);
  };

  const saveDraft = async (): Promise<void> => {
    if (!client || !validation?.valid) return;
    try {
      await mutate(client, {
        action: 'save',
        scope: targetScope,
        original_id: originalScope === targetScope ? originalId : null,
        snippet: draft,
      });
      setOriginalId(draft.id);
      setOriginalScope(targetScope);
    } catch {
      // The store exposes the typed bridge error in the dialog.
    }
  };

  const copySelected = async (): Promise<void> => {
    if (!client || !selected) return;
    await mutate(client, {
      action: 'copy',
      from_scope: selected.scope,
      id: selected.snippet.id,
      to_scope: targetScope,
      new_id: null,
      title: null,
    }).catch(() => undefined);
  };

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(open) => { if (!open) close(); }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-snippet-manager__modal">
        <AriaDialog aria-label={t('snippets.manager.title')} className="lf-dialog">
          <div className="lf-dialog__header">
            <Heading slot="title" className="lf-dialog__title">{t('snippets.manager.title')}</Heading>
            <AriaButton className="lf-dialog__close" onPress={close} aria-label={t('common.close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>
          <div className="lf-snippet-manager">
            <aside className="lf-snippet-manager__browser">
              <Input label={t('snippets.search')} value={query} onChange={setQuery} />
              <Input label={t('snippets.tags')} value={tagFilter} onChange={setTagFilter} />
              <Input label={t('snippets.versionFilter')} value={versionFilter} onChange={setVersionFilter} />
              <div className="lf-snippet-manager__filters">
                <Select
                  label={t('snippets.scope')}
                  items={[{ id: 'all', label: t('snippets.all') }, ...['builtin', ...EDITABLE_SCOPES].map((id) => ({ id, label: t(`snippets.scopes.${id}`) }))]}
                  value={scopeFilter}
                  onChange={(key) => { setScopeFilter(String(key)); }}
                />
                <Select
                  label={t('snippets.mode')}
                  items={[{ id: 'all', label: t('snippets.all') }, ...MODES.map((id) => ({ id, label: t(`snippets.modes.${id}`) }))]}
                  value={modeFilter}
                  onChange={(key) => { setModeFilter(String(key)); }}
                />
              </div>
              <div className="lf-snippet-manager__toolbar">
                <Button size="sm" variant="primary" onPress={() => {
                  setSelected(null); setDraft(blankSnippet()); setOriginalId(null); setOriginalScope(null); setTargetScope('project');
                }}>{t('snippets.new')}</Button>
                <Button size="sm" variant="secondary" onPress={() => {
                  if (!selected) return;
                  setSelected(null);
                  setDraft({ ...selected.snippet, id: `${selected.snippet.id}-copy`, title: `${selected.snippet.title} copy` });
                  setOriginalId(null);
                  setOriginalScope(null);
                  setTargetScope(selected.scope === 'builtin' ? 'project' : selected.scope);
                }} isDisabled={!selected}>{t('snippets.duplicate')}</Button>
              </div>
              <ul className="lf-snippet-manager__list" aria-label={t('snippets.manager.list')}>
                {listWindow.shown.map((definition) => (
                  <li key={`${definition.scope}:${definition.snippet.id}`}>
                    <button type="button" onClick={() => { selectDefinition(definition); }}>
                      <span>{definition.snippet.title}</span>
                      <small>{t(`snippets.scopes.${definition.scope}`)}{definition.effective ? '' : ` · ${t('snippets.shadowed')}`}</small>
                    </button>
                  </li>
                ))}
              </ul>
              {listWindow.hidden > 0 ? (
                <p className="lf-snippet-manager__truncated" role="status">
                  {t('snippets.manager.truncated', { shown: listWindow.shown.length, total: list.snippets.length })}
                </p>
              ) : null}
            </aside>

            <section className="lf-snippet-manager__editor">
              <div className="lf-snippet-manager__row">
                <Input label={t('snippets.id')} value={draft.id} onChange={(id) => { setDraft({ ...draft, id }); }} />
                <Select
                  label={t('snippets.destinationScope')}
                  items={EDITABLE_SCOPES.map((id) => ({ id, label: t(`snippets.scopes.${id}`) }))}
                  value={targetScope}
                  onChange={(key) => { setTargetScope(String(key) as SnippetScope); }}
                />
              </div>
              <Input label={t('snippets.title')} value={draft.title} onChange={(title) => { setDraft({ ...draft, title }); }} />
              <Input label={t('snippets.description')} value={draft.description} onChange={(description) => { setDraft({ ...draft, description }); }} />
              <Input label={t('snippets.tags')} value={draft.tags.join(', ')} onChange={(tags) => {
                setDraft({ ...draft, tags: tags.split(',').map((tag) => tag.trim()).filter(Boolean) });
              }} />
              <Input label={t('snippets.version')} value={draft['lilypond-version'] ?? ''} onChange={(version) => {
                setDraft({ ...draft, 'lilypond-version': version || null });
              }} />
              <Select
                label={t('snippets.followUp.label')}
                items={[
                  { id: 'none', label: t('snippets.followUp.none') },
                  { id: 'catalog', label: t('snippets.followUp.catalog') },
                  { id: 'override-generator', label: t('snippets.followUp.override-generator') },
                ]}
                value={draft['follow-up'] ?? 'none'}
                onChange={(key) => {
                  const followUp = String(key);
                  setDraft({
                    ...draft,
                    'follow-up': followUp === 'none'
                      ? null
                      : followUp as snippetListResult.SnippetFollowUpDto,
                  });
                }}
              />
              <TextArea label={t('snippets.body')} rows={9} value={draft.body} onChange={(body) => { setDraft({ ...draft, body }); }} />

              <div className="lf-snippet-manager__checks">
                <fieldset><legend>{t('snippets.mode')}</legend>{MODES.map((mode) => (
                  <Checkbox key={mode} label={t(`snippets.modes.${mode}`)} isSelected={draft.modes.includes(mode)} onChange={(checked) => {
                    setDraft({ ...draft, modes: checked ? [...draft.modes, mode] : draft.modes.filter((item) => item !== mode) });
                  }} />
                ))}</fieldset>
                <fieldset><legend>{t('snippets.quickGroups')}</legend>{GROUPS.map((group) => (
                  <Checkbox key={group} label={t(`snippets.groups.${group}`)} isSelected={draft['quick-insert'].includes(group)} onChange={(checked) => {
                    setDraft({ ...draft, 'quick-insert': checked ? [...draft['quick-insert'], group] : draft['quick-insert'].filter((item) => item !== group) });
                  }} />
                ))}</fieldset>
              </div>

              <div className="lf-snippet-manager__preview" aria-live="polite">
                <h3>{t('snippets.preview')}</h3>
                {validation?.valid && validation.preview ? (
                  <><pre>{validation.preview.text}</pre><p>{t('snippets.tabstops')}: {validation.preview.tabstops.map((tabstop) => String(tabstop.index)).join(' → ')}</p></>
                ) : (
                  <ul>{validation?.problems.map((problem) => <li key={`${problem.field}:${String(problem.offset ?? '')}`}>{problem.field}{problem.offset == null ? '' : ` @ ${String(problem.offset)}`}: {problem.message}</li>)}</ul>
                )}
              </div>

              {list.recoveries.map((recovery) => (
                <p key={recovery.preserved} role="status" className="lf-snippet-manager__recovery">
                  {t('snippets.recovered', { scope: recovery.scope, path: recovery.preserved, reason: recovery.reason })}
                </p>
              ))}
              {error ? <p role="alert" className="lf-snippet-manager__error">{error.message}</p> : null}

              <div className="lf-snippet-manager__actions">
                <Button variant="secondary" isDisabled={!client || !selected} onPress={() => { void copySelected(); }}>{t('snippets.copyToScope')}</Button>
                <Button variant="secondary" isDisabled={!client} onPress={() => {
                  void (async () => {
                    const source = await pickSnippetImportPath();
                    if (source && client) await mutate(client, { action: 'import', source, scope: targetScope, replace: false });
                  })().catch(() => undefined);
                }}>{t('snippets.import')}</Button>
                <Button variant="secondary" isDisabled={!client} onPress={() => {
                  void (async () => {
                    const destination = await pickSnippetExportPath();
                    if (destination && client) await mutate(client, { action: 'export', destination, scope: targetScope, ids: [] });
                  })().catch(() => undefined);
                }}>{t('snippets.exportScope')}</Button>
                <Button variant="ghost" isDisabled={!client || !selected || selected.scope === 'builtin'} onPress={() => {
                  if (client && selected && selected.scope !== 'builtin') {
                    void mutate(client, { action: 'delete', scope: selected.scope, id: selected.snippet.id }).then(() => { setSelected(null); setOriginalId(null); setOriginalScope(null); }).catch(() => undefined);
                  }
                }}>{t('snippets.delete')}</Button>
                <span className="lf-snippet-manager__spacer" />
                <Checkbox label={t('snippets.enabled')} isSelected={draft.enabled} onChange={(enabled) => { setDraft({ ...draft, enabled }); }} />
                <Button variant="primary" isDisabled={!client || !validation?.valid || status === 'loading'} onPress={() => { void saveDraft(); }}>{t('snippets.save')}</Button>
              </div>
            </section>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
