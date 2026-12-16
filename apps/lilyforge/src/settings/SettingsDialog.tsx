// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Settings dialog (restructured after the authoring tools).
 *
 * Categories down the side and one category's settings beside them, each as a row: a label a
 * person reads, a line of help, the control, and — only where it says something — who set the
 * value and when a change takes effect. A search across every setting replaces the category while
 * it has text. Keyboard shortcuts are a category of their own.
 *
 * What each setting is called and how it is edited comes from `registry.ts`; what it is worth, who
 * set it and when it applies still come from the backend. Every change is written the moment it is
 * made, at the scope chosen in the header — there is no Save button, because there is nothing to
 * save that has not already been saved.
 *
 * Mounted once in `Shell.tsx` and opened imperatively — see `stores/settingsUiStore.ts`.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';
import { Button as AriaButton, Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { KeybindingsSettings } from '../commands/keybindings/KeybindingsSettings.js';
import { ICONS } from '../design-system/icons.js';
import { Input, SegmentedControl } from '../design-system/primitives/index.js';
import { useProjectStore } from '../stores/projectStore.js';
import { useSettingsStore } from '../stores/settingsStore.js';
import { useSettingsUiStore } from '../stores/settingsUiStore.js';
import { getValueAtPath } from './jsonSchema.js';
import { categoryHasChanges, entriesFor, matches, originOf, visibleCategories } from './model.js';
import type { CategoryId, SettingEntry } from './registry.js';
import {
  PathControl,
  SegmentedSettingControl,
  SelectControl,
  SliderControl,
  StepperControl,
  SwitchControl,
  TextControl,
  type ControlProps,
} from './SettingControls.js';
import { DeviceControl, FontControl, LocaleControl, TargetsControl, ThemeControl } from './SpecialControls.js';
import '../design-system/primitives/Dialog.css';
import './SettingsDialog.css';

const CloseIcon = ICONS.close;
const ResetIcon = ICONS.reset;

function Control(props: ControlProps) {
  switch (props.entry.control.kind) {
    case 'switch':
      return <SwitchControl {...props} />;
    case 'select':
      return <SelectControl {...props} />;
    case 'segmented':
      return <SegmentedSettingControl {...props} />;
    case 'stepper':
      return <StepperControl {...props} />;
    case 'slider':
      return <SliderControl {...props} />;
    case 'path':
      return <PathControl {...props} />;
    case 'text':
      return <TextControl {...props} />;
    case 'theme':
      return <ThemeControl {...props} />;
    case 'locale':
      return <LocaleControl {...props} />;
    case 'font':
      return <FontControl {...props} />;
    case 'device':
      return <DeviceControl {...props} />;
    case 'targets':
      return <TargetsControl {...props} />;
  }
}

/** When a change takes effect, in words — nothing for `immediate`, which is what a user expects. */
function appliesLabel(t: TFunction, applies: string | undefined): string | null {
  switch (applies) {
    case 'next-build':
      return t('settings.applies.nextBuild');
    case 'restart-project':
      return t('settings.applies.restartProject');
    case 'restart-application':
      return t('settings.applies.restartApplication');
    default:
      return null;
  }
}

/** Who set a value the current scope did not: said as a phrase, not as a layer name. */
function setElsewhereLabel(t: TFunction, layer: string): string {
  switch (layer) {
    case 'user':
      return t('settings.setForUser');
    case 'workspace':
    case 'project':
      return t('settings.setForWorkspace');
    default:
      return t('settings.setForSession');
  }
}

function SettingRow({ entry }: { entry: SettingEntry }) {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const settingsValue = useSettingsStore((store) => store.settings);
  const applies = useSettingsStore((store) => store.applies);
  const scope = useSettingsStore((store) => store.scope);
  const set = useSettingsStore((store) => store.set);
  const reset = useSettingsStore((store) => store.reset);
  const [error, setError] = useState<string | null>(null);

  const value = getValueAtPath(settingsValue?.value, entry.key);
  const origin = originOf(settingsValue?.origins ?? [], entry.key);
  const setHere = origin === scope;
  const appliesClass = applies.find((candidate) => candidate.key === entry.key)?.applies;
  const appliesText = appliesLabel(t, appliesClass);
  const labelId = `lf-setting-${entry.key.replace(/[^a-z0-9]+/gi, '-')}`;

  const outcome = (ok: boolean) => {
    setError(ok ? null : (useSettingsStore.getState().error?.message ?? t('settings.rejected')));
    return ok;
  };
  const props: ControlProps = {
    entry,
    value,
    onCommit: async (next) => (client ? outcome(await set(client, entry.key, next)) : false),
    onReset: async () => (client ? outcome(await reset(client, entry.key)) : false),
  };
  // The theme and language controls write through `appearance.ts`, which also applies them; a
  // map of target bindings is edited in the LilyPond manager. Neither has a reset of its own here.
  const resettable = setHere && !['theme', 'locale', 'targets'].includes(entry.control.kind);

  // Beside the control on an ordinary row; after the label on a wide one, where the control fills
  // the row and a button in front of it would push it off its edge.
  const resetButton = resettable ? (
    <AriaButton
      className="lf-setting__reset"
      aria-label={t('settings.resetNamed', { name: entry.label(t) })}
      onPress={() => { void props.onReset(); }}
    >
      <ResetIcon aria-hidden="true" />
    </AriaButton>
  ) : null;

  return (
    <div className={['lf-setting', entry.wide ? 'lf-setting--wide' : null].filter(Boolean).join(' ')}>
      <div className="lf-setting__text-block">
        <div className="lf-setting__label" id={labelId}>
          {entry.label(t)}
          {setHere ? (
            <span className="lf-setting__modified">{t('settings.modified')}</span>
          ) : origin !== 'default' ? (
            <span className="lf-setting__elsewhere">{setElsewhereLabel(t, origin)}</span>
          ) : null}
          {appliesText ? (
            <span className="lf-setting__applies" data-restart={appliesClass === 'next-build' ? undefined : 'true'}>
              {appliesText}
            </span>
          ) : null}
          {entry.wide ? resetButton : null}
        </div>
        {entry.help ? <p className="lf-setting__help">{entry.help(t)}</p> : null}
        {error ? (
          <p className="lf-setting__error" role="alert">
            {error}
          </p>
        ) : null}
      </div>
      <div className="lf-setting__control" aria-labelledby={labelId} role="group">
        {entry.wide ? null : resetButton}
        <Control {...props} />
      </div>
    </div>
  );
}

/** Entries grouped by their section label, in registry order. */
function sections(entries: readonly SettingEntry[], t: TFunction): [string, SettingEntry[]][] {
  const grouped = new Map<string, SettingEntry[]>();
  for (const entry of entries) {
    const title = entry.section(t);
    grouped.set(title, [...(grouped.get(title) ?? []), entry]);
  }
  return [...grouped.entries()];
}

export function SettingsDialog(): React.JSX.Element {
  const { t } = useTranslation();
  const bridgeClient = useBridgeClient();
  const isOpen = useSettingsUiStore((store) => store.isOpen);
  const close = useSettingsUiStore((store) => store.close);
  const settingsValue = useSettingsStore((store) => store.settings);
  const schema = useSettingsStore((store) => store.schema);
  const loadSchema = useSettingsStore((store) => store.loadSchema);
  const applies = useSettingsStore((store) => store.applies);
  const scopes = useSettingsStore((store) => store.scopes);
  const scope = useSettingsStore((store) => store.scope);
  const setScope = useSettingsStore((store) => store.setScope);
  const projectOpen = useProjectStore((store) => store.project !== null);
  const [category, setCategory] = useState<CategoryId>('appearance');
  const [query, setQuery] = useState('');

  useEffect(() => {
    if (isOpen && bridgeClient && !schema) {
      void loadSchema(bridgeClient);
    }
  }, [isOpen, bridgeClient, schema, loadSchema]);

  // A workspace write needs a workspace: with no project open, every write goes to this computer.
  const writableScopes = scopes.filter((candidate) => candidate === 'user' || projectOpen);
  useEffect(() => {
    if (!writableScopes.includes(scope)) setScope('user');
  }, [writableScopes, scope, setScope]);

  // For one project, only the settings a project may hold.
  const entries = useMemo(() => {
    const all = entriesFor(schema);
    if (scope !== 'workspace') return all;
    const userOnly = new Set(applies.filter((entry) => entry['user-only']).map((entry) => entry.key));
    return all.filter((entry) => !userOnly.has(entry.key));
  }, [schema, scope, applies]);
  const categories = useMemo(() => visibleCategories(entries), [entries]);
  const origins = settingsValue?.origins ?? [];
  const searching = query.trim() !== '';
  const found = searching ? entries.filter((entry) => matches(entry, query, t)) : [];
  const active = categories.find((candidate) => candidate.id === category) ?? categories[0];
  const loaded = Boolean(schema && settingsValue && bridgeClient);

  const scopeControl =
    writableScopes.length > 1 ? (
      <div className="lf-settings__scope">
        <SegmentedControl
          aria-label={t('settings.scope')}
          options={writableScopes.map((id) => ({
            id,
            label: id === 'workspace' ? t('settings.scopeWorkspace') : t('settings.scopeUser'),
          }))}
          value={scope}
          onChange={setScope}
        />
        <span className="lf-settings__scope-hint">
          {scope === 'workspace' ? t('settings.scopeWorkspaceHint') : t('settings.scopeUserHint')}
        </span>
      </div>
    ) : null;

  return (
    <ModalOverlay
      isOpen={isOpen}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      isDismissable
      className="lf-dialog__overlay"
    >
      <Modal className="lf-dialog__modal lf-settings__modal">
        <AriaDialog aria-label={t('settings.title')} className="lf-settings">
          <div className="lf-settings__header">
            <Heading slot="title" className="lf-settings__title">
              {t('settings.title')}
            </Heading>
            <AriaButton className="lf-dialog__close" onPress={close} aria-label={t('common.close', 'Close')}>
              <CloseIcon aria-hidden="true" className="lf-dialog__close-icon" />
            </AriaButton>
          </div>

          <div className="lf-settings__body">
            <nav className="lf-settings__side" aria-label={t('settings.categoriesLabel')}>
              <div className="lf-settings__search">
                <Input
                  variant="bare"
                  icon="search"
                  type="search"
                  label={t('settings.search')}
                  placeholder={t('settings.search')}
                  value={query}
                  onChange={setQuery}
                />
              </div>
              <ul className="lf-settings__categories">
                {categories.map((candidate) => {
                  const Icon = ICONS[candidate.icon];
                  const hits = searching ? found.filter((entry) => entry.category === candidate.id).length : 0;
                  const current = !searching && candidate.id === active?.id;
                  return (
                    <li key={candidate.id}>
                      <AriaButton
                        className="lf-settings__category"
                        aria-current={current ? 'page' : undefined}
                        data-dimmed={searching && hits === 0 ? 'true' : undefined}
                        onPress={() => {
                          setQuery('');
                          setCategory(candidate.id);
                        }}
                      >
                        <Icon aria-hidden="true" className="lf-settings__category-icon" />
                        <span className="lf-settings__category-label">{candidate.label(t)}</span>
                        {searching ? (
                          hits > 0 ? (
                            <span className="lf-settings__count">{hits}</span>
                          ) : null
                        ) : categoryHasChanges(candidate.id, entries, origins) ? (
                          <span className="lf-settings__changed" title={t('settings.hasChanges')}>
                            <span className="lf-visually-hidden">{t('settings.hasChanges')}</span>
                          </span>
                        ) : null}
                      </AriaButton>
                    </li>
                  );
                })}
              </ul>
            </nav>

            <main className="lf-settings__pane">
              {!loaded ? (
                <p className="lf-settings__loading">{t('settings.loading')}</p>
              ) : searching ? (
                <>
                  <div className="lf-settings__pane-header">
                    <div className="lf-settings__pane-title">
                      <h3>{t('settings.results', { query: query.trim() })}</h3>
                      <p>{t('settings.resultCount', { count: found.length })}</p>
                    </div>
                    {scopeControl}
                  </div>
                  <div className="lf-settings__sections">
                    {found.length === 0 ? (
                      <p className="lf-settings__empty">{t('settings.noResults')}</p>
                    ) : (
                      categories.map((candidate) => {
                        const inCategory = found.filter((entry) => entry.category === candidate.id);
                        return inCategory.length > 0 ? (
                          <section key={candidate.id} className="lf-settings__section">
                            <h4 className="lf-label-micro">{candidate.label(t)}</h4>
                            <div className="lf-settings__group">
                              {inCategory.map((entry) => (
                                <SettingRow key={entry.key} entry={entry} />
                              ))}
                            </div>
                          </section>
                        ) : null;
                      })
                    )}
                  </div>
                </>
              ) : active ? (
                <>
                  <div className="lf-settings__pane-header">
                    <div className="lf-settings__pane-title">
                      <h3>{active.label(t)}</h3>
                      <p>{active.description(t)}</p>
                    </div>
                    {active.id === 'keybindings' ? null : scopeControl}
                  </div>
                  {active.id === 'keybindings' ? (
                    <div className="lf-settings__keybindings">
                      <KeybindingsSettings />
                    </div>
                  ) : (
                    <div className="lf-settings__sections">
                      {sections(
                        entries.filter((entry) => entry.category === active.id),
                        t,
                      ).map(([title, inSection]) => (
                        <section key={title} className="lf-settings__section">
                          <h4 className="lf-label-micro">{title}</h4>
                          <div className="lf-settings__group">
                            {inSection.map((entry) => (
                              <SettingRow key={entry.key} entry={entry} />
                            ))}
                          </div>
                        </section>
                      ))}
                    </div>
                  )}
                </>
              ) : null}
            </main>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
