// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The custom-instrumentation workflow inside the new-project wizard.
 *
 * Three steps — the ensemble, its targets and layout, and a review of the exact files — over one
 * specification. Every choice offered comes from `project/instrumentation-catalog`; every problem,
 * file and line shown comes from `project/generate-preview`. Nothing here decides what LilyPond
 * the project will contain.
 */

import { useEffect, useId, useMemo, useState } from 'react';
import {
  Button as AriaButton,
  ComboBox,
  Input as AriaInput,
  ListBox,
  ListBoxItem,
  Popover,
} from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { ChevronDown, ChevronUp, X as RemoveIcon } from 'lucide-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { StatusChip } from '../design-system/composites/index.js';
import { Button, Checkbox, Input, Select, Switch, Tooltip } from '../design-system/primitives/index.js';
import { log } from '../log.js';
import {
  addInstrument,
  groupItems,
  moveItem,
  removeItem,
  scoreRows,
  ungroup,
  updateGroup,
  updateInstrument,
  type GroupKind,
  type GroupSpec,
  type InstrumentSpec,
  type ScoreRow,
  type Spec,
} from './ensembleEditing.js';
import {
  folderNameProblem,
  useAdvancedWizardStore,
} from './advancedWizardStore.js';
import './AdvancedWizard.css';

/** How long after the last edit the preview is asked for. */
const PREVIEW_DELAY_MS = 200;

const GROUP_KINDS: GroupKind[] = ['bracket', 'brace', 'choir', 'square', 'none'];
const STAFF_TYPES = ['single', 'grand', 'percussion', 'tablature', 'vocal'] as const;
type StaffType = (typeof STAFF_TYPES)[number];
type Staff = NonNullable<InstrumentSpec['staff']>;

function nonEmpty(text: string | undefined): string | undefined {
  return text === undefined || text === '' ? undefined : text;
}

function option(id: string, label?: string): { id: string; label: string } {
  return { id, label: label ?? id };
}

function problemsAt(problems: readonly { path: string }[] | undefined, prefix: string): number {
  return (problems ?? []).filter((problem) => problem.path === prefix || problem.path.startsWith(`${prefix}.`)).length;
}

/** The current step's content. The dialog owns the step list and the actions. */
export function AdvancedWizard(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const { catalog, catalogError, revision, step } = useAdvancedWizardStore();

  useEffect(() => {
    if (client) {
      void useAdvancedWizardStore.getState().loadCatalog(client);
    }
  }, [client]);

  useEffect(() => {
    if (!client) {
      return undefined;
    }
    const timer = setTimeout(() => { void useAdvancedWizardStore.getState().refreshPreview(client); }, PREVIEW_DELAY_MS);
    return () => { clearTimeout(timer); };
  }, [client, revision]);

  useEffect(() => () => { useAdvancedWizardStore.getState().cancelValidation(); }, []);

  if (catalogError) {
    return <p role="alert" className="lf-advanced-wizard__error">{catalogError}</p>;
  }
  if (!catalog) {
    return <p role="status">{t('advancedWizard.loading')}</p>;
  }
  return step === 'ensemble' ? <EnsembleStep /> : step === 'targets' ? <TargetsStep /> : <ReviewStep />;
}

/** Type to find a catalogue instrument; choosing one adds it to the score. */
function AddInstrument({ items, onAdd }: {
  items: readonly { id: string; label: string }[];
  onAdd: (id: string) => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  const [query, setQuery] = useState('');
  return (
    <ComboBox
      aria-label={t('advancedWizard.addInstrument')}
      className="lf-field lf-advanced-wizard__add"
      defaultItems={items}
      menuTrigger="focus"
      value={null}
      inputValue={query}
      onInputChange={setQuery}
      onChange={(id) => {
        if (id !== null) {
          onAdd(String(id));
          setQuery('');
        }
      }}
    >
      <AriaInput className="lf-input" placeholder={t('advancedWizard.addInstrument')} />
      <Popover className="lf-select__popover">
        <ListBox<{ id: string; label: string }> className="lf-select__listbox">
          {(item) => (
            <ListBoxItem id={item.id} textValue={item.label} className="lf-select__option">{item.label}</ListBoxItem>
          )}
        </ListBox>
      </Popover>
    </ComboBox>
  );
}

/** A group's delimiter in the margin of its rows, as it is printed at the left of a system. */
function Delimiter({ kind }: { kind: GroupKind }): React.JSX.Element {
  return (
    <span className={`lf-advanced-wizard__delimiter is-${kind}`} aria-hidden="true">
      {kind === 'brace' ? (
        <svg viewBox="0 0 8 100" preserveAspectRatio="none" fill="none" stroke="currentColor">
          <path d="M7 1C1 12 8 38 1 50C8 62 1 88 7 99" vectorEffect="non-scaling-stroke" strokeWidth="1.5" />
        </svg>
      ) : null}
    </span>
  );
}

function EnsembleStep(): React.JSX.Element {
  const { t } = useTranslation();
  const store = useAdvancedWizardStore();
  const { catalog, spec, selected, checked, preview } = store;
  const [pendingPreset, setPendingPreset] = useState<string | null>(null);
  const [groupKind, setGroupKind] = useState<GroupKind>('bracket');
  const rows = useMemo(() => scoreRows(spec), [spec]);

  if (!catalog) {
    return <></>;
  }
  const instruments = spec.instruments ?? [];
  const groups = spec.groups ?? [];
  const nameOf = (id: string): string =>
    nonEmpty(instruments.find((instrument) => instrument.id === id)?.name)
      ?? nonEmpty(groups.find((group) => group.id === id)?.name)
      ?? id;
  const checkedRows = rows.filter((row) => checked.includes(row.id));
  const siblings = checkedRows.every((row) => row.parent === checkedRows[0]?.parent);
  const selectedInstrument = instruments.findIndex((instrument) => instrument.id === selected);
  const selectedGroup = groups.findIndex((group) => group.id === selected);
  const instrumentToEdit = instruments[selectedInstrument];
  const groupToEdit = groups[selectedGroup];
  const replacement = catalog.presets.find((preset) => preset.id === pendingPreset);

  const renderRow = (row: ScoreRow): React.JSX.Element => {
    const instrument = instruments.find((candidate) => candidate.id === row.id);
    const group = groups.find((candidate) => candidate.id === row.id);
    const kind = group?.kind ?? 'bracket';
    const path = row.kind === 'instrument'
      ? `instruments[${String(instruments.findIndex((candidate) => candidate.id === row.id))}]`
      : `groups[${String(groups.findIndex((candidate) => candidate.id === row.id))}]`;
    const problems = problemsAt(preview?.problems, path);
    const label = group
      ? t('advancedWizard.groupRow', { kind: t(`advancedWizard.groupKind.${kind}`), name: nameOf(row.id) })
      : nameOf(row.id);
    const staff = instrument ? staffOf(instrument) : null;
    return (
      <li key={row.id}>
        <div
          className={['lf-advanced-wizard__score-row', group ? 'is-group' : null, selected === row.id ? 'is-selected' : null]
            .filter(Boolean)
            .join(' ')}
        >
          <AriaButton
            className="lf-advanced-wizard__score-item"
            aria-current={selected === row.id}
            onPress={() => { store.select(row.id); }}
          >
            <span className="lf-advanced-wizard__score-name">{nameOf(row.id)}</span>
            {problems > 0 ? <StatusChip tone="error" label={t('advancedWizard.problemCount', { number: problems })} /> : null}
            <span className="lf-advanced-wizard__score-meta">
              {group
                ? t(`advancedWizard.groupKind.${kind}`)
                : staff && 'clef' in staff && staff.clef
                  ? staff.clef
                  : staff ? t(`advancedWizard.staffTypes.${staff.type}`) : null}
            </span>
          </AriaButton>
          <span className="lf-advanced-wizard__row-actions">
            <Tooltip content={t('advancedWizard.moveUp')}>
              <Button variant="ghost" size="sm" isIconOnly aria-label={t('advancedWizard.moveUpNamed', { name: label })} isDisabled={row.position === 0} onPress={() => { store.edit((value) => moveItem(value, row.id, -1)); }}>
                <ChevronUp aria-hidden="true" size={14} />
              </Button>
            </Tooltip>
            <Tooltip content={t('advancedWizard.moveDown')}>
              <Button variant="ghost" size="sm" isIconOnly aria-label={t('advancedWizard.moveDownNamed', { name: label })} isDisabled={row.position === row.siblings - 1} onPress={() => { store.edit((value) => moveItem(value, row.id, 1)); }}>
                <ChevronDown aria-hidden="true" size={14} />
              </Button>
            </Tooltip>
            <Tooltip content={group ? t('advancedWizard.ungroup') : t('advancedWizard.remove')}>
              <Button
                variant="ghost"
                size="sm"
                isIconOnly
                aria-label={group ? t('advancedWizard.ungroupNamed', { name: label }) : t('advancedWizard.removeNamed', { name: label })}
                onPress={() => {
                  store.edit((value) => removeItem(value, row.id));
                  if (selected === row.id) {
                    store.select(null);
                  }
                }}
              >
                <RemoveIcon aria-hidden="true" size={14} />
              </Button>
            </Tooltip>
          </span>
          <Checkbox
            aria-label={label}
            className="lf-advanced-wizard__score-check"
            isSelected={checked.includes(row.id)}
            onChange={() => { store.toggleChecked(row.id); }}
          />
        </div>
        {group ? (
          <div className="lf-advanced-wizard__members">
            <Delimiter kind={kind} />
            {renderRows(row.id)}
          </div>
        ) : null}
      </li>
    );
  };
  const renderRows = (parent: string | null): React.JSX.Element => (
    <ul className="lf-advanced-wizard__rows">
      {rows.filter((row) => row.parent === parent).map(renderRow)}
    </ul>
  );

  return (
    <div className="lf-advanced-wizard__ensemble">
      <div className="lf-advanced-wizard__toolbar">
        <Select
          aria-label={t('advancedWizard.startFromPreset')}
          label={t('advancedWizard.startFromPreset')}
          className="lf-advanced-wizard__preset"
          placeholder={t('advancedWizard.startFromPreset')}
          items={catalog.presets.map((preset) => option(preset.id, preset.name))}
          value={pendingPreset}
          onChange={(key) => {
            const preset = catalog.presets.find((candidate) => candidate.id === key);
            if (preset && instruments.length === 0) {
              store.startFrom(preset.spec);
            } else {
              setPendingPreset(preset?.id ?? null);
            }
          }}
        />
        <AddInstrument
          items={catalog.instruments.map((entry) =>
            option(entry.id, `${entry.spec.name} · ${t(`advancedWizard.family.${entry.family}`)}`))}
          onAdd={(id) => {
            const entry = catalog.instruments.find((candidate) => candidate.id === id);
            if (entry) {
              const next = addInstrument(store.spec, entry.spec);
              store.edit(() => next);
              store.select(next.instruments?.at(-1)?.id ?? null);
            }
          }}
        />
        <Button
          variant="ghost"
          isDisabled={instruments.length === 0}
          onPress={() => { store.startFrom({ 'spec-version': catalog['spec-version'] }); }}
        >
          {t('advancedWizard.startEmpty')}
        </Button>
      </div>
      {replacement ? (
        <div className="lf-advanced-wizard__replace" role="status">
          <span>{t('advancedWizard.replaceWarning', { preset: replacement.name })}</span>
          <Button size="sm" onPress={() => { store.startFrom(replacement.spec); setPendingPreset(null); }}>
            {t('advancedWizard.replace')}
          </Button>
          <Button size="sm" variant="ghost" onPress={() => { setPendingPreset(null); }}>{t('newProjectWizard.cancel')}</Button>
        </div>
      ) : null}

      <div className="lf-advanced-wizard__columns">
        <section aria-label={t('advancedWizard.scoreOrder')} className="lf-advanced-wizard__order">
          <div className={['lf-advanced-wizard__system', checkedRows.length > 0 ? 'is-grouping' : null].filter(Boolean).join(' ')}>
            {rows.length === 0 ? <p className="lf-advanced-wizard__hint">{t('advancedWizard.noInstruments')}</p> : renderRows(null)}
          </div>
          {checkedRows.length > 0 ? (
            <div className="lf-advanced-wizard__grouping">
              <Select
                label={t('advancedWizard.groupKindLabel')}
                items={GROUP_KINDS.map((kind) => option(kind, t(`advancedWizard.groupKind.${kind}`)))}
                value={groupKind}
                onChange={(key) => { setGroupKind(String(key) as GroupKind); }}
              />
              <Button
                isDisabled={!siblings}
                onPress={() => {
                  store.edit((value) => groupItems(value, checkedRows.map((row) => row.id), groupKind));
                  store.clearChecked();
                }}
              >
                {t('advancedWizard.groupChecked')}
              </Button>
            </div>
          ) : rows.length > 1 ? (
            <p className="lf-advanced-wizard__hint">{t('advancedWizard.groupHint')}</p>
          ) : null}
          {!siblings ? <p className="lf-advanced-wizard__hint" role="note">{t('advancedWizard.groupSiblingsOnly')}</p> : null}
        </section>

        <section aria-label={t('advancedWizard.details')} className="lf-advanced-wizard__details">
          {instrumentToEdit ? (
            <InstrumentEditor key={instrumentToEdit.id} index={selectedInstrument} instrument={instrumentToEdit} />
          ) : groupToEdit ? (
            <GroupEditor key={groupToEdit.id} index={selectedGroup} group={groupToEdit} />
          ) : rows.length > 0 ? (
            <p className="lf-advanced-wizard__hint">{t('advancedWizard.selectToEdit')}</p>
          ) : null}
        </section>
      </div>
    </div>
  );
}

function FieldProblems({ prefix }: { prefix: string }): React.JSX.Element | null {
  const preview = useAdvancedWizardStore((state) => state.preview);
  const problems = (preview?.problems ?? []).filter((problem) => problem.path === prefix || problem.path.startsWith(`${prefix}.`));
  if (problems.length === 0) {
    return null;
  }
  return (
    <ul className="lf-advanced-wizard__problems" role="alert">
      {problems.map((problem) => (
        <li key={`${problem.code}:${problem.path}`} className={`is-${problem.severity}`}>
          <code>{problem.path}</code> {problem.message}
        </li>
      ))}
    </ul>
  );
}

function staffOf(instrument: InstrumentSpec): Staff {
  return instrument.staff ?? { type: 'single', clef: 'treble' };
}

function defaultStaff(type: StaffType): Staff {
  switch (type) {
    case 'grand': return { type, staves: ['treble', 'bass'] };
    case 'percussion': return { type, lines: 5 };
    case 'tablature': return { type, clef: 'treble_8', tuning: 'guitar', notation: true };
    case 'vocal': return { type, clef: 'treble', lyrics: true };
    case 'single': return { type, clef: 'treble' };
  }
}

function InstrumentEditor({ index, instrument }: { index: number; instrument: InstrumentSpec }): React.JSX.Element {
  const { t } = useTranslation();
  const store = useAdvancedWizardStore();
  const catalog = store.catalog;
  // The editor is keyed by the instrument's id, so this draft starts over when another is chosen.
  const [id, setId] = useState(instrument.id);
  const hints = useId();
  if (!catalog) {
    return <></>;
  }
  const update = (patch: Partial<InstrumentSpec>): void => {
    store.edit((value) => updateInstrument(value, instrument.id, patch));
  };
  const staff = staffOf(instrument);
  const clefs = catalog.clefs.map((clef) => option(clef));
  const count = instrument.count ?? 1;
  const setStaff = (next: Staff): void => { update({ staff: next }); };

  return (
    <div className="lf-advanced-wizard__editor">
      <h3>{instrument.name || instrument.id}</h3>
      <FieldProblems prefix={`instruments[${String(index)}]`} />
      <div className="lf-advanced-wizard__grid">
        <Input label={t('advancedWizard.name')} value={instrument.name} onChange={(name) => { update({ name }); }} />
        <Input label={t('advancedWizard.shortName')} value={instrument['short-name'] ?? ''} onChange={(value) => { update({ 'short-name': value }); }} />
        <Input
          label={t('advancedWizard.count')}
          inputMode="numeric"
          value={String(count)}
          onChange={(value) => {
            const parsed = Number.parseInt(value, 10);
            update({ count: Number.isNaN(parsed) ? 0 : parsed, ...(parsed === 2 ? {} : { combine: 'separate' as const }) });
          }}
        />
        {count === 2 ? (
          <Select
            label={t('advancedWizard.combine')}
            items={[option('separate', t('advancedWizard.combineSeparate')), option('part-combine', t('advancedWizard.combinePartCombine'))]}
            value={instrument.combine ?? 'separate'}
            onChange={(key) => { update({ combine: String(key) as InstrumentSpec['combine'] }); }}
          />
        ) : null}
        <Select
          label={t('advancedWizard.roleLabel')}
          items={[option('solo', t('advancedWizard.roleSolo')), option('section', t('advancedWizard.roleSection'))]}
          value={instrument.role ?? 'solo'}
          onChange={(key) => {
            const role = String(key) as NonNullable<InstrumentSpec['role']>;
            update({ role, ...(role === 'solo' ? { divisi: 0 } : {}) });
          }}
        />
        {instrument.role === 'section' ? (
          <Select
            label={t('advancedWizard.divisi')}
            items={[option('0', t('advancedWizard.divisiNone')), option('2'), option('3'), option('4')]}
            value={String(instrument.divisi ?? 0)}
            onChange={(key) => { update({ divisi: Number(key) }); }}
          />
        ) : null}
        <Input
          label={t('advancedWizard.transposition')}
          value={instrument.transposition ?? ''}
          onChange={(value) => { update({ transposition: value.trim() ? value.trim() : null }); }}
          aria-describedby={`${hints}-transposition`}
        />
        <Input
          label={t('advancedWizard.doubles')}
          value={(instrument.doubles ?? []).join(', ')}
          onChange={(value) => { update({ doubles: value.split(',').map((part) => part.trim()).filter(Boolean) }); }}
          aria-describedby={`${hints}-doubles`}
        />
        <Select
          label={t('advancedWizard.midiInstrument')}
          items={[option('', t('advancedWizard.none')), ...catalog['midi-instruments'].map((name) => option(name))]}
          value={instrument['midi-instrument'] ?? ''}
          onChange={(key) => { update({ 'midi-instrument': String(key) || null }); }}
        />
        <Input
          label={t('advancedWizard.id')}
          value={id}
          onChange={setId}
          onBlur={() => {
            if (id !== instrument.id) {
              update({ id });
              store.select(id);
            }
          }}
          aria-describedby={`${hints}-id`}
        />
        <Checkbox label={t('advancedWizard.part')} isSelected={instrument.part ?? true} onChange={(part) => { update({ part }); }} />
      </div>

      <h4>{t('advancedWizard.staff')}</h4>
      <div className="lf-advanced-wizard__grid">
        <Select
          label={t('advancedWizard.staffType')}
          items={STAFF_TYPES.map((type) => option(type, t(`advancedWizard.staffTypes.${type}`)))}
          value={staff.type}
          onChange={(key) => { setStaff(defaultStaff(String(key) as StaffType)); }}
        />
        {staff.type === 'single' || staff.type === 'vocal' || staff.type === 'tablature' ? (
          <Select label={t('advancedWizard.clef')} items={clefs} value={staff.clef ?? 'treble'} onChange={(key) => { setStaff({ ...staff, clef: String(key) }); }} />
        ) : null}
        {staff.type === 'grand' ? (
          <>
            <Select
              label={t('advancedWizard.staves')}
              items={[option('2'), option('3', t('advancedWizard.stavesWithPedal'))]}
              value={String(staff.staves.length)}
              onChange={(key) => { setStaff({ type: 'grand', staves: key === '3' ? ['treble', 'bass', 'bass'] : ['treble', 'bass'] }); }}
            />
            {staff.staves.map((clef, position) => (
              <Select
                key={String(position)}
                label={t('advancedWizard.staffClef', { number: position + 1 })}
                items={clefs}
                value={clef}
                onChange={(key) => { setStaff({ type: 'grand', staves: staff.staves.map((current, at) => (at === position ? String(key) : current)) }); }}
              />
            ))}
          </>
        ) : null}
        {staff.type === 'percussion' ? (
          <Select
            label={t('advancedWizard.lines')}
            items={[option('5'), option('1')]}
            value={String(staff.lines ?? 5)}
            onChange={(key) => { setStaff({ type: 'percussion', lines: Number(key) }); }}
          />
        ) : null}
        {staff.type === 'tablature' ? (
          <>
            <Select label={t('advancedWizard.tuning')} items={catalog.tunings.map((tuning) => option(tuning))} value={staff.tuning ?? 'guitar'} onChange={(key) => { setStaff({ ...staff, tuning: String(key) }); }} />
            <Checkbox label={t('advancedWizard.notation')} isSelected={staff.notation ?? true} onChange={(notation) => { setStaff({ ...staff, notation }); }} />
          </>
        ) : null}
        {staff.type === 'vocal' ? (
          <Checkbox label={t('advancedWizard.lyrics')} isSelected={staff.lyrics ?? true} onChange={(lyrics) => { setStaff({ ...staff, lyrics }); }} />
        ) : null}
      </div>
      <dl className="lf-advanced-wizard__help">
        <dt>{t('advancedWizard.transposition')}</dt>
        <dd id={`${hints}-transposition`}>{t('advancedWizard.transpositionHint')}</dd>
        <dt>{t('advancedWizard.doubles')}</dt>
        <dd id={`${hints}-doubles`}>{t('advancedWizard.doublesHint')}</dd>
        <dt>{t('advancedWizard.id')}</dt>
        <dd id={`${hints}-id`}>{t('advancedWizard.idHint')}</dd>
      </dl>
    </div>
  );
}

function GroupEditor({ index, group }: { index: number; group: GroupSpec }): React.JSX.Element {
  const { t } = useTranslation();
  const store = useAdvancedWizardStore();
  const [id, setId] = useState(group.id);
  return (
    <div className="lf-advanced-wizard__editor">
      <h3>{nonEmpty(group.name) ?? group.id}</h3>
      <FieldProblems prefix={`groups[${String(index)}]`} />
      <div className="lf-advanced-wizard__grid">
        <Input
          label={t('advancedWizard.id')}
          value={id}
          onChange={setId}
          onBlur={() => {
            if (id !== group.id) {
              store.edit((value) => updateGroup(value, group.id, { id }));
              store.select(id);
            }
          }}
        />
        <Input label={t('advancedWizard.groupName')} value={group.name ?? ''} onChange={(name) => { store.edit((value) => updateGroup(value, group.id, { name })); }} />
        <Select
          label={t('advancedWizard.groupKindLabel')}
          items={GROUP_KINDS.map((kind) => option(kind, t(`advancedWizard.groupKind.${kind}`)))}
          value={group.kind ?? 'bracket'}
          onChange={(key) => { store.edit((value) => updateGroup(value, group.id, { kind: String(key) as GroupKind })); }}
        />
      </div>
      <Button onPress={() => { store.edit((value) => ungroup(value, group.id)); store.select(null); }}>
        {t('advancedWizard.ungroup')}
      </Button>
    </div>
  );
}

type ScoreTargetKey = 'full-score' | 'study-score';

type Paper = NonNullable<NonNullable<NonNullable<Spec['targets']>['parts']>['paper']>;

/** Paper size and orientation, beside the page they describe. */
function PaperFields({ paper, sizes, isDisabled, onChange }: {
  paper: Paper | undefined;
  sizes: readonly { id: string; label: string }[];
  isDisabled: boolean;
  onChange: (paper: Paper) => void;
}): React.JSX.Element {
  const { t } = useTranslation();
  const orientation = paper?.orientation ?? 'portrait';
  return (
    <>
      <div className="lf-advanced-wizard__paper">
        <Select label={t('advancedWizard.paperSize')} isDisabled={isDisabled} items={sizes} value={paper?.size ?? 'a4'} onChange={(size) => { onChange({ ...paper, size: String(size) }); }} />
        <span className={`lf-advanced-wizard__page is-${orientation}`} aria-hidden="true" />
      </div>
      <Select
        label={t('advancedWizard.orientation')}
        isDisabled={isDisabled}
        items={[option('portrait', t('advancedWizard.portrait')), option('landscape', t('advancedWizard.landscape'))]}
        value={orientation}
        onChange={(next) => { onChange({ ...paper, orientation: String(next) as 'portrait' | 'landscape' }); }}
      />
    </>
  );
}

function TargetsStep(): React.JSX.Element {
  const { t } = useTranslation();
  const hints = useId();
  const store = useAdvancedWizardStore();
  const { catalog, spec, saveSpec } = store;
  if (!catalog) {
    return <></>;
  }
  const music = spec.music ?? {};
  const project = spec.project ?? {};
  const targets = spec.targets ?? {};
  const languages = catalog.languages.at(-1)?.languages ?? [];
  const edit = (change: (value: Spec) => Spec): void => { store.edit(change); };
  const setMusic = (patch: Partial<NonNullable<Spec['music']>>): void => { edit((value) => ({ ...value, music: { ...value.music, ...patch } })); };
  const setProject = (patch: Partial<NonNullable<Spec['project']>>): void => { edit((value) => ({ ...value, project: { ...value.project, ...patch } })); };
  const paperItems = catalog['paper-sizes'].map((size) => option(size));
  const houseStyle = spec['house-style'];

  const scoreTarget = (key: ScoreTargetKey, fallbackEnabled: boolean): React.JSX.Element => {
    const target = targets[key] ?? { enabled: fallbackEnabled };
    const setTarget = (patch: Partial<typeof target>): void => {
      edit((value) => ({ ...value, targets: { ...value.targets, [key]: { ...target, ...patch } } }));
    };
    const off = !target.enabled;
    return (
      <div role="group" aria-label={t(`advancedWizard.target.${key}`)} className="lf-advanced-wizard__target">
        <div className="lf-advanced-wizard__target-head">
          <h4>{t(`advancedWizard.target.${key}`)}</h4>
          <Switch aria-label={t('advancedWizard.enabled')} isSelected={target.enabled} onChange={(enabled) => { setTarget({ enabled }); }} />
        </div>
        <PaperFields paper={target.paper} sizes={paperItems} isDisabled={off} onChange={(paper) => { setTarget({ paper }); }} />
        <Select
          label={t('advancedWizard.scorePitch')}
          isDisabled={off}
          items={[option('transposed', t('advancedWizard.transposed')), option('concert', t('advancedWizard.concert'))]}
          value={target.pitch ?? 'transposed'}
          onChange={(pitch) => { setTarget({ pitch: String(pitch) as 'transposed' | 'concert' }); }}
        />
        <Input
          label={t('advancedWizard.staffSize')}
          isDisabled={off}
          inputMode="numeric"
          value={target['staff-size'] ? String(target['staff-size']) : ''}
          onChange={(size) => { const parsed = Number.parseInt(size, 10); setTarget({ 'staff-size': Number.isNaN(parsed) ? null : parsed }); }}
          description={t('advancedWizard.staffSizeHint')}
        />
        <Checkbox label={t('advancedWizard.midi')} isDisabled={off} isSelected={target.midi ?? false} onChange={(midi) => { setTarget({ midi }); }} />
      </div>
    );
  };
  const parts = targets.parts ?? { enabled: true };
  const setParts = (patch: Partial<typeof parts>): void => {
    edit((value) => ({ ...value, targets: { ...value.targets, parts: { ...parts, ...patch } } }));
  };

  return (
    <div className="lf-advanced-wizard__step">
      <FieldProblems prefix="project" />
      <FieldProblems prefix="music" />
      <FieldProblems prefix="targets" />
      <FieldProblems prefix="layout" />
      <FieldProblems prefix="house-style" />
      <div className="lf-advanced-wizard__grid is-thirds">
        <Input label={t('advancedWizard.title')} value={project.title ?? ''} onChange={(title) => { setProject({ title }); }} />
        <Input label={t('advancedWizard.subtitle')} value={project.subtitle ?? ''} onChange={(subtitle) => { setProject({ subtitle }); }} />
        <Input label={t('advancedWizard.composer')} value={project.composer ?? ''} onChange={(composer) => { setProject({ composer }); }} />
      </div>

      <h3>{t('advancedWizard.musicHeading')}</h3>
      <div className="lf-advanced-wizard__grid is-thirds">
        <div className="lf-advanced-wizard__key">
        <Input label={t('advancedWizard.keyTonic')} value={music['key-tonic'] ?? 'c'} onChange={(tonic) => { setMusic({ 'key-tonic': tonic.trim() }); }} aria-describedby={`${hints}-key`} />
        <Select
          label={t('advancedWizard.keyMode')}
          items={(['major', 'minor', 'ionian', 'dorian', 'phrygian', 'lydian', 'mixolydian', 'aeolian', 'locrian'] as const).map((mode) => option(mode))}
          value={music['key-mode'] ?? 'major'}
          onChange={(mode) => { setMusic({ 'key-mode': String(mode) as NonNullable<typeof music['key-mode']> }); }}
        />
        </div>
        <Input label={t('advancedWizard.time')} value={music.time ?? '4/4'} onChange={(time) => { setMusic({ time: time.trim() }); }} />
        <Select
          label={t('advancedWizard.pitchEntry')}
          items={(['relative', 'fixed', 'absolute'] as const).map((entry) => option(entry, t(`advancedWizard.pitchEntries.${entry}`)))}
          value={music['pitch-entry'] ?? 'relative'}
          onChange={(entry) => { setMusic({ 'pitch-entry': String(entry) as 'relative' | 'fixed' | 'absolute' }); }}
        />
        <Select label={t('advancedWizard.language')} items={languages.map((language) => option(language))} value={music.language ?? 'nederlands'} onChange={(language) => { setMusic({ language: String(language) }); }} />
        <Input label={t('advancedWizard.lilypondVersion')} value={music['lilypond-version'] ?? catalog['oldest-lilypond']} onChange={(version) => { setMusic({ 'lilypond-version': version }); }} aria-describedby={`${hints}-version`} />
      </div>
      <dl className="lf-advanced-wizard__help">
        <dt>{t('advancedWizard.keyTonic')}</dt>
        <dd id={`${hints}-key`}>{t('advancedWizard.keyHint')}</dd>
        <dt>{t('advancedWizard.lilypondVersion')}</dt>
        <dd id={`${hints}-version`}>{t('advancedWizard.lilypondVersionHint', { oldest: catalog['oldest-lilypond'] })}</dd>
      </dl>

      <h3>{t('advancedWizard.targetsHeading')}</h3>
      <div className="lf-advanced-wizard__targets">
        {scoreTarget('full-score', true)}
        {scoreTarget('study-score', false)}
        <div role="group" aria-label={t('advancedWizard.target.parts')} className="lf-advanced-wizard__target">
          <div className="lf-advanced-wizard__target-head">
            <h4>{t('advancedWizard.target.parts')}</h4>
            <Switch aria-label={t('advancedWizard.enabled')} isSelected={parts.enabled} onChange={(enabled) => { setParts({ enabled }); }} />
          </div>
          <PaperFields paper={parts.paper} sizes={paperItems} isDisabled={!parts.enabled} onChange={(paper) => { setParts({ paper }); }} />
          <Checkbox label={t('advancedWizard.compressRests')} isDisabled={!parts.enabled} isSelected={parts['compress-rests'] ?? true} onChange={(compress) => { setParts({ 'compress-rests': compress }); }} />
        </div>
      </div>

      <h3>{t('advancedWizard.files')}</h3>
      <div className="lf-advanced-wizard__grid is-thirds">
        <Select
          label={t('advancedWizard.layout')}
          items={(['per-instrument', 'shared-music', 'single-file'] as const).map((layout) => option(layout, t(`advancedWizard.layouts.${layout}`)))}
          value={spec.layout ?? 'per-instrument'}
          onChange={(layout) => { edit((value) => ({ ...value, layout: String(layout) as NonNullable<Spec['layout']> })); }}
        />
        <Select
          label={t('advancedWizard.houseStyle')}
          items={[option('none', t('advancedWizard.none')), option('generate', t('advancedWizard.houseStyleGenerate')), option('include', t('advancedWizard.houseStyleInclude'))]}
          value={houseStyle?.kind ?? 'none'}
          onChange={(kind) => {
            edit((value) => ({
              ...value,
              'house-style': kind === 'generate' ? { kind: 'generate' } : kind === 'include' ? { kind: 'include', path: '' } : null,
            }));
          }}
        />
        {houseStyle?.kind === 'include' ? (
          <Input
            label={t('advancedWizard.houseStylePath')}
            value={houseStyle.path}
            onChange={(path) => { edit((value) => ({ ...value, 'house-style': { kind: 'include', path } })); }}
            description={t('advancedWizard.houseStylePathHint')}
          />
        ) : null}
      </div>
      <Checkbox label={t('advancedWizard.saveSpec')} isSelected={saveSpec} onChange={store.setSaveSpec} />
    </div>
  );
}

/** Commands, strings and comments, in the editor's own syntax colours. */
const SOURCE_TOKEN = /("(?:\\.|[^"\\])*")|(\\[A-Za-z]+(?:-[A-Za-z]+)*)|(%.*)/g;

function Source({ text }: { text: string }): React.JSX.Element {
  const parts: React.ReactNode[] = [];
  let end = 0;
  for (const match of text.matchAll(SOURCE_TOKEN)) {
    parts.push(text.slice(end, match.index));
    const kind = match[1] !== undefined ? 'string' : match[2] !== undefined ? 'keyword' : 'comment';
    parts.push(<span key={match.index} className={`is-${kind}`}>{match[0]}</span>);
    end = match.index + match[0].length;
  }
  parts.push(text.slice(end));
  return <>{parts}</>;
}

function ReviewStep(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const store = useAdvancedWizardStore();
  const { preview, previewRevision, revision, previewError, parentDirectory, folderName, validation, validationStatus, validationError, createResult, createError } = store;
  const [shownFile, setShownFile] = useState<string | null>(null);
  const project = preview?.project ?? null;
  const errors = (preview?.problems ?? []).filter((problem) => problem.severity === 'error');
  const warnings = (preview?.problems ?? []).filter((problem) => problem.severity === 'warning');
  const nameProblem = folderNameProblem(folderName);
  const current = previewRevision === revision;
  const file = project?.files.find((candidate) => candidate.path === shownFile) ?? project?.files.find((candidate) => candidate.kind === 'full-score') ?? project?.files[0];

  const handlePickFolder = async (): Promise<void> => {
    try {
      const path = await pickProjectFolder();
      if (path) {
        store.setParentDirectory(path);
      }
    } catch (pickError: unknown) {
      log.error('new-project-wizard', 'could not open the folder picker', pickError);
    }
  };

  const targetOf = (path: string) => project?.targets.find((target) => target.entry === path);
  const shownTarget = file ? targetOf(file.path) : undefined;

  return (
    <div className="lf-advanced-wizard__step">
      <div className="lf-advanced-wizard__destination">
        <Input label={t('newProjectWizard.parentDirectory')} value={parentDirectory} isReadOnly />
        <Button onPress={() => { void handlePickFolder(); }}>{t('newProjectWizard.chooseFolder')}</Button>
        <Input
          label={t('newProjectWizard.projectName')}
          value={folderName}
          onChange={store.setFolderName}
          isInvalid={nameProblem !== null}
          errorMessage={nameProblem ? t(nameProblem) : undefined}
        />
      </div>
      {preview?.destination ? <p role="alert" className="lf-advanced-wizard__error">{preview.destination.message}</p> : null}
      {previewError ? <p role="alert" className="lf-advanced-wizard__error">{previewError}</p> : null}
      {!current ? <p role="status" className="lf-advanced-wizard__hint">{t('advancedWizard.previewUpdating')}</p> : null}

      {errors.length > 0 || warnings.length > 0 ? (
        <section aria-label={t('advancedWizard.problems')}>
          <h3>{t('advancedWizard.problemsHeading', { errors: errors.length, warnings: warnings.length })}</h3>
          <ul className="lf-advanced-wizard__problems">
            {[...errors, ...warnings].map((problem) => (
              <li key={`${problem.code}:${problem.path}`} className={`is-${problem.severity}`}>
                <StatusChip tone={problem.severity === 'error' ? 'error' : 'warning'} label={t(`advancedWizard.severity.${problem.severity}`)} />
                <code>{problem.path}</code> {problem.message} <code>{problem.code}</code>
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {project ? (
        <div className="lf-advanced-wizard__review">
          <section aria-label={t('advancedWizard.files')} className="lf-advanced-wizard__files">
            <h3>{t('advancedWizard.filesHeading', { number: project.files.length })}</h3>
            <ul className="lf-advanced-wizard__tree">
              {project.files.map((candidate, index) => {
                const slash = candidate.path.lastIndexOf('/') + 1;
                const directory = candidate.path.slice(0, slash);
                const target = targetOf(candidate.path);
                return (
                  <li key={candidate.path}>
                    {directory && !project.files[index - 1]?.path.startsWith(directory) ? (
                      <span className="lf-advanced-wizard__directory" aria-hidden="true">{directory}</span>
                    ) : null}
                    <AriaButton
                      className={['lf-advanced-wizard__file', directory ? 'is-nested' : null].filter(Boolean).join(' ')}
                      aria-current={candidate.path === file?.path}
                      onPress={() => { setShownFile(candidate.path); }}
                    >
                      <span className="lf-advanced-wizard__file-name">
                        <span className="lf-visually-hidden">{directory}</span>{candidate.path.slice(slash)}
                      </span>
                      {target ? <span className="lf-advanced-wizard__file-role">{t(`advancedWizard.role.${target.role}`)}</span> : null}
                    </AriaButton>
                  </li>
                );
              })}
            </ul>
          </section>
          <section aria-label={t('advancedWizard.source')} className="lf-advanced-wizard__source">
            {file ? (
              <>
                <h3>
                  <code>{file.path}</code>
                  {shownTarget ? (
                    <span className="lf-advanced-wizard__hint">
                      {shownTarget.name}{shownTarget.default ? ` · ${t('advancedWizard.default')}` : ''}
                    </span>
                  ) : null}
                </h3>
                <pre tabIndex={0} aria-label={t('advancedWizard.sourceOf', { path: file.path })}><Source text={file.contents} /></pre>
              </>
            ) : null}
          </section>
        </div>
      ) : null}

      <section aria-label={t('advancedWizard.validation')} className="lf-advanced-wizard__validation">
        <div className="lf-advanced-wizard__row">
          <Button isDisabled={!client || !project || !current || errors.length > 0 || validationStatus === 'running'} onPress={() => { if (client) void store.validate(client); }}>
            {t('advancedWizard.validate')}
          </Button>
          {validationStatus === 'running' ? (
            <>
              <p role="status">{t('advancedWizard.validating')}</p>
              <Button variant="ghost" onPress={store.cancelValidation}>{t('newProjectWizard.cancel')}</Button>
            </>
          ) : <p className="lf-advanced-wizard__hint">{t('advancedWizard.validateHint')}</p>}
        </div>
        {validationError ? <p role="alert" className="lf-advanced-wizard__error">{validationError}</p> : null}
        {validation ? (
          <ul className="lf-advanced-wizard__builds" role="status">
            {validation.toolchain ? <li>{t('advancedWizard.validatedWith', { version: validation.toolchain })}</li> : null}
            {validation.builds.map((build) => (
              <li key={build.entry}>
                <StatusChip
                  tone={build.status === 'succeeded' ? 'success' : build.status === 'succeeded-with-warnings' ? 'warning' : 'error'}
                  label={t(`advancedWizard.buildStatus.${build.status}`)}
                />
                {' '}{build.name} · <code>{build.entry}</code> · {t('advancedWizard.buildCounts', { errors: build.errors, warnings: build.warnings, ms: build['duration-ms'] })}
                {build.detail ? <div>{build.detail}</div> : null}
                {build.messages.length > 0 ? <ul>{build.messages.map((line) => <li key={line}>{line}</li>)}</ul> : null}
              </li>
            ))}
          </ul>
        ) : null}
      </section>

      {createResult?.refusal ? <p role="alert" className="lf-advanced-wizard__error">{createResult.refusal.message}</p> : null}
      {createError ? <p role="alert" className="lf-advanced-wizard__error">{createError}</p> : null}
    </div>
  );
}
