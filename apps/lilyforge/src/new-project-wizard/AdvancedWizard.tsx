// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The custom-instrumentation workflow inside the new-project wizard.
 *
 * Three steps — the ensemble, its targets and layout, and a review of the exact files — over one
 * specification. Every choice offered comes from `project/instrumentation-catalog`; every problem,
 * file and line shown comes from `project/generate-preview`. Nothing here decides what LilyPond
 * the project will contain.
 */

import { useEffect, useMemo, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ChevronDown, ChevronUp, X as RemoveIcon } from 'lucide-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { pickProjectFolder } from '../bridge/dialog.js';
import { StatusChip } from '../design-system/composites/index.js';
import { Button, Checkbox, Input, Select, Tabs, Tooltip } from '../design-system/primitives/index.js';
import { log } from '../log.js';
import { requestOpenProject } from '../project/projectLifecycle.js';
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
  type Spec,
} from './ensembleEditing.js';
import {
  destinationOf,
  folderNameProblem,
  useAdvancedWizardStore,
  type WizardStep,
} from './advancedWizardStore.js';
import { useNewProjectWizardStore } from './newProjectWizardStore.js';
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

export function AdvancedWizard(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const store = useAdvancedWizardStore();
  const { catalog, catalogError, revision, step } = store;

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

  return (
    <div className="lf-advanced-wizard">
      <Tabs
        aria-label={t('advancedWizard.steps')}
        selectedKey={step}
        onSelectionChange={(key) => { store.setStep(String(key) as WizardStep); }}
        items={[
          { id: 'ensemble', label: t('advancedWizard.stepEnsemble'), content: <EnsembleStep /> },
          { id: 'targets', label: t('advancedWizard.stepTargets'), content: <TargetsStep /> },
          { id: 'review', label: t('advancedWizard.stepReview'), content: <ReviewStep /> },
        ]}
      />
    </div>
  );
}

function EnsembleStep(): React.JSX.Element {
  const { t } = useTranslation();
  const store = useAdvancedWizardStore();
  const { catalog, spec, selected, checked, preview } = store;
  const [presetId, setPresetId] = useState('');
  const [instrumentKind, setInstrumentKind] = useState('');
  const [groupKind, setGroupKind] = useState<GroupKind>('bracket');
  const rows = useMemo(() => scoreRows(spec), [spec]);

  if (!catalog) {
    return <></>;
  }
  const instruments = spec.instruments ?? [];
  const groups = spec.groups ?? [];
  const nameOf = (id: string): string => {
    const name = instruments.find((instrument) => instrument.id === id)?.name
      ?? groups.find((group) => group.id === id)?.name
      ?? '';
    return name === '' ? id : name;
  };
  const checkedRows = rows.filter((row) => checked.includes(row.id));
  const siblings = checkedRows.every((row) => row.parent === checkedRows[0]?.parent);
  const selectedInstrument = instruments.findIndex((instrument) => instrument.id === selected);
  const selectedGroup = groups.findIndex((group) => group.id === selected);
  const instrumentToEdit = instruments[selectedInstrument];
  const groupToEdit = groups[selectedGroup];

  return (
    <div className="lf-advanced-wizard__step">
      <div className="lf-advanced-wizard__row">
        <Select
          label={t('advancedWizard.preset')}
          items={catalog.presets.map((preset) => option(preset.id, preset.name))}
          value={presetId || null}
          onChange={(key) => { setPresetId(String(key)); }}
        />
        <Button
          isDisabled={!presetId}
          onPress={() => {
            const preset = catalog.presets.find((candidate) => candidate.id === presetId);
            if (preset) {
              store.startFrom(preset.spec);
            }
          }}
        >
          {t('advancedWizard.startFromPreset')}
        </Button>
        <Button variant="ghost" onPress={() => { store.startFrom({ 'spec-version': catalog['spec-version'] }); }}>
          {t('advancedWizard.startEmpty')}
        </Button>
      </div>
      {presetId ? (
        <p className="lf-advanced-wizard__hint">
          {catalog.presets.find((preset) => preset.id === presetId)?.description}
        </p>
      ) : null}

      <div className="lf-advanced-wizard__row">
        <Select
          label={t('advancedWizard.instrument')}
          items={catalog.instruments.map((entry) =>
            option(entry.id, `${entry.spec.name} · ${t(`advancedWizard.family.${entry.family}`)}`))}
          value={instrumentKind || null}
          onChange={(key) => { setInstrumentKind(String(key)); }}
        />
        <Button
          isDisabled={!instrumentKind}
          onPress={() => {
            const entry = catalog.instruments.find((candidate) => candidate.id === instrumentKind);
            if (entry) {
              const next = addInstrument(store.spec, entry.spec);
              store.edit(() => next);
              store.select(next.instruments?.at(-1)?.id ?? null);
            }
          }}
        >
          {t('advancedWizard.addInstrument')}
        </Button>
      </div>

      <div className="lf-advanced-wizard__columns">
        <section aria-label={t('advancedWizard.scoreOrder')} className="lf-advanced-wizard__order">
          <h3>{t('advancedWizard.scoreOrder')}</h3>
          {rows.length === 0 ? <p className="lf-advanced-wizard__hint">{t('advancedWizard.noInstruments')}</p> : null}
          <ul className="lf-advanced-wizard__rows">
            {rows.map((row) => {
              const path = row.kind === 'instrument'
                ? `instruments[${String(instruments.findIndex((instrument) => instrument.id === row.id))}]`
                : `groups[${String(groups.findIndex((group) => group.id === row.id))}]`;
              const problems = problemsAt(preview?.problems, path);
              const label = row.kind === 'group'
                ? t('advancedWizard.groupRow', { kind: t(`advancedWizard.groupKind.${groups.find((group) => group.id === row.id)?.kind ?? 'bracket'}`), name: nameOf(row.id) })
                : nameOf(row.id);
              return (
                <li
                  key={row.id}
                  className={['lf-advanced-wizard__score-row', selected === row.id ? 'is-selected' : null].filter(Boolean).join(' ')}
                  style={{ paddingInlineStart: `calc(${String(row.depth)} * var(--space-4))` }}
                >
                  <Checkbox
                    label={label}
                    isSelected={checked.includes(row.id)}
                    onChange={() => { store.toggleChecked(row.id); }}
                  />
                  <Button variant="ghost" size="sm" onPress={() => { store.select(row.id); }}>
                    {t('advancedWizard.edit')}
                  </Button>
                  {problems > 0 ? <StatusChip tone="error" label={t('advancedWizard.problemCount', { number: problems })} /> : null}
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
                    <Tooltip content={row.kind === 'group' ? t('advancedWizard.ungroup') : t('advancedWizard.remove')}>
                      <Button
                        variant="ghost"
                        size="sm"
                        isIconOnly
                        aria-label={row.kind === 'group' ? t('advancedWizard.ungroupNamed', { name: label }) : t('advancedWizard.removeNamed', { name: label })}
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
                </li>
              );
            })}
          </ul>
          <div className="lf-advanced-wizard__row">
            <Select
              label={t('advancedWizard.groupKindLabel')}
              items={GROUP_KINDS.map((kind) => option(kind, t(`advancedWizard.groupKind.${kind}`)))}
              value={groupKind}
              onChange={(key) => { setGroupKind(String(key) as GroupKind); }}
            />
            <Button
              isDisabled={checkedRows.length === 0 || !siblings}
              onPress={() => {
                store.edit((value) => groupItems(value, checkedRows.map((row) => row.id), groupKind));
                store.clearChecked();
              }}
            >
              {t('advancedWizard.groupChecked')}
            </Button>
          </div>
          {checkedRows.length > 0 && !siblings ? (
            <p className="lf-advanced-wizard__hint" role="note">{t('advancedWizard.groupSiblingsOnly')}</p>
          ) : null}
        </section>

        <section aria-label={t('advancedWizard.details')} className="lf-advanced-wizard__details">
          {instrumentToEdit ? (
            <InstrumentEditor key={instrumentToEdit.id} index={selectedInstrument} instrument={instrumentToEdit} />
          ) : groupToEdit ? (
            <GroupEditor key={groupToEdit.id} index={selectedGroup} group={groupToEdit} />
          ) : (
            <p className="lf-advanced-wizard__hint">{t('advancedWizard.selectToEdit')}</p>
          )}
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
          description={t('advancedWizard.idHint')}
        />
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
          description={t('advancedWizard.transpositionHint')}
        />
        <Input
          label={t('advancedWizard.doubles')}
          value={(instrument.doubles ?? []).join(', ')}
          onChange={(value) => { update({ doubles: value.split(',').map((part) => part.trim()).filter(Boolean) }); }}
          description={t('advancedWizard.doublesHint')}
        />
        <Select
          label={t('advancedWizard.midiInstrument')}
          items={[option('', t('advancedWizard.none')), ...catalog['midi-instruments'].map((name) => option(name))]}
          value={instrument['midi-instrument'] ?? ''}
          onChange={(key) => { update({ 'midi-instrument': String(key) || null }); }}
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

function TargetsStep(): React.JSX.Element {
  const { t } = useTranslation();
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
  const orientationItems = [option('portrait', t('advancedWizard.portrait')), option('landscape', t('advancedWizard.landscape'))];
  const houseStyle = spec['house-style'];

  const scoreTarget = (key: ScoreTargetKey, fallbackEnabled: boolean): React.JSX.Element => {
    const target = targets[key] ?? { enabled: fallbackEnabled };
    const setTarget = (patch: Partial<typeof target>): void => {
      edit((value) => ({ ...value, targets: { ...value.targets, [key]: { ...target, ...patch } } }));
    };
    return (
      <fieldset className="lf-advanced-wizard__fieldset">
        <legend>{t(`advancedWizard.target.${key}`)}</legend>
        <Checkbox label={t('advancedWizard.enabled')} isSelected={target.enabled} onChange={(enabled) => { setTarget({ enabled }); }} />
        <Select label={t('advancedWizard.paperSize')} items={paperItems} value={target.paper?.size ?? 'a4'} onChange={(size) => { setTarget({ paper: { ...target.paper, size: String(size) } }); }} />
        <Select label={t('advancedWizard.orientation')} items={orientationItems} value={target.paper?.orientation ?? 'portrait'} onChange={(orientation) => { setTarget({ paper: { ...target.paper, orientation: String(orientation) as 'portrait' | 'landscape' } }); }} />
        <Select
          label={t('advancedWizard.scorePitch')}
          items={[option('transposed', t('advancedWizard.transposed')), option('concert', t('advancedWizard.concert'))]}
          value={target.pitch ?? 'transposed'}
          onChange={(pitch) => { setTarget({ pitch: String(pitch) as 'transposed' | 'concert' }); }}
        />
        <Input
          label={t('advancedWizard.staffSize')}
          inputMode="numeric"
          value={target['staff-size'] ? String(target['staff-size']) : ''}
          onChange={(size) => { const parsed = Number.parseInt(size, 10); setTarget({ 'staff-size': Number.isNaN(parsed) ? null : parsed }); }}
          description={t('advancedWizard.staffSizeHint')}
        />
        <Checkbox label={t('advancedWizard.midi')} isSelected={target.midi ?? false} onChange={(midi) => { setTarget({ midi }); }} />
      </fieldset>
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
      <div className="lf-advanced-wizard__grid">
        <Input label={t('advancedWizard.title')} value={project.title ?? ''} onChange={(title) => { setProject({ title }); }} />
        <Input label={t('advancedWizard.subtitle')} value={project.subtitle ?? ''} onChange={(subtitle) => { setProject({ subtitle }); }} />
        <Input label={t('advancedWizard.composer')} value={project.composer ?? ''} onChange={(composer) => { setProject({ composer }); }} />
      </div>
      <div className="lf-advanced-wizard__grid">
        <Input label={t('advancedWizard.lilypondVersion')} value={music['lilypond-version'] ?? catalog['oldest-lilypond']} onChange={(version) => { setMusic({ 'lilypond-version': version }); }} description={t('advancedWizard.lilypondVersionHint', { oldest: catalog['oldest-lilypond'] })} />
        <Select label={t('advancedWizard.language')} items={languages.map((language) => option(language))} value={music.language ?? 'nederlands'} onChange={(language) => { setMusic({ language: String(language) }); }} />
        <Select
          label={t('advancedWizard.pitchEntry')}
          items={(['relative', 'fixed', 'absolute'] as const).map((entry) => option(entry, t(`advancedWizard.pitchEntries.${entry}`)))}
          value={music['pitch-entry'] ?? 'relative'}
          onChange={(entry) => { setMusic({ 'pitch-entry': String(entry) as 'relative' | 'fixed' | 'absolute' }); }}
        />
        <Input label={t('advancedWizard.keyTonic')} value={music['key-tonic'] ?? 'c'} onChange={(tonic) => { setMusic({ 'key-tonic': tonic.trim() }); }} description={t('advancedWizard.transpositionHint')} />
        <Select
          label={t('advancedWizard.keyMode')}
          items={(['major', 'minor', 'ionian', 'dorian', 'phrygian', 'lydian', 'mixolydian', 'aeolian', 'locrian'] as const).map((mode) => option(mode))}
          value={music['key-mode'] ?? 'major'}
          onChange={(mode) => { setMusic({ 'key-mode': String(mode) as NonNullable<typeof music['key-mode']> }); }}
        />
        <Input label={t('advancedWizard.time')} value={music.time ?? '4/4'} onChange={(time) => { setMusic({ time: time.trim() }); }} />
      </div>
      <div className="lf-advanced-wizard__targets">
        {scoreTarget('full-score', true)}
        {scoreTarget('study-score', false)}
        <fieldset className="lf-advanced-wizard__fieldset">
          <legend>{t('advancedWizard.target.parts')}</legend>
          <Checkbox label={t('advancedWizard.enabled')} isSelected={parts.enabled} onChange={(enabled) => { setParts({ enabled }); }} />
          <Select label={t('advancedWizard.paperSize')} items={paperItems} value={parts.paper?.size ?? 'a4'} onChange={(size) => { setParts({ paper: { ...parts.paper, size: String(size) } }); }} />
          <Select label={t('advancedWizard.orientation')} items={orientationItems} value={parts.paper?.orientation ?? 'portrait'} onChange={(orientation) => { setParts({ paper: { ...parts.paper, orientation: String(orientation) as 'portrait' | 'landscape' } }); }} />
          <Checkbox label={t('advancedWizard.compressRests')} isSelected={parts['compress-rests'] ?? true} onChange={(compress) => { setParts({ 'compress-rests': compress }); }} />
        </fieldset>
      </div>
      <div className="lf-advanced-wizard__grid">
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
        <Checkbox label={t('advancedWizard.saveSpec')} isSelected={saveSpec} onChange={store.setSaveSpec} />
      </div>
    </div>
  );
}

function ReviewStep(): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const store = useAdvancedWizardStore();
  const { preview, previewRevision, revision, previewError, parentDirectory, folderName, validation, validationStatus, validationError, creating, createResult, createError } = store;
  const [shownFile, setShownFile] = useState<string | null>(null);
  const project = preview?.project ?? null;
  const errors = (preview?.problems ?? []).filter((problem) => problem.severity === 'error');
  const warnings = (preview?.problems ?? []).filter((problem) => problem.severity === 'warning');
  const into = destinationOf(parentDirectory, folderName);
  const nameProblem = folderNameProblem(folderName);
  const current = previewRevision === revision;
  const file = project?.files.find((candidate) => candidate.path === shownFile) ?? project?.files.find((candidate) => candidate.kind === 'full-score') ?? project?.files[0];
  const canCreate = Boolean(client && project && current && errors.length === 0 && into && !nameProblem && !preview?.destination && !creating);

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

  const handleCreate = async (): Promise<void> => {
    if (!client) {
      return;
    }
    const root = await store.create(client);
    if (root) {
      useNewProjectWizardStore.getState().close();
      store.reset();
      requestOpenProject(client, root);
    }
  };

  return (
    <div className="lf-advanced-wizard__step">
      <div className="lf-advanced-wizard__row">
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
        <div className="lf-advanced-wizard__columns">
          <section aria-label={t('advancedWizard.files')} className="lf-advanced-wizard__files">
            <h3>{t('advancedWizard.filesHeading', { number: project.files.length })}</h3>
            <ul className="lf-advanced-wizard__rows">
              {project.files.map((candidate) => (
                <li key={candidate.path}>
                  <Button variant={candidate.path === file?.path ? 'secondary' : 'ghost'} size="sm" onPress={() => { setShownFile(candidate.path); }} aria-current={candidate.path === file?.path}>
                    {candidate.path}
                  </Button>
                </li>
              ))}
            </ul>
            <h3>{t('advancedWizard.targetsHeading')}</h3>
            <ul className="lf-advanced-wizard__targets-list">
              {project.targets.map((target) => (
                <li key={target.entry}>
                  {target.name} · <code>{target.entry}</code> ({t(`advancedWizard.role.${target.role}`)}){target.default ? ` · ${t('advancedWizard.default')}` : ''}
                </li>
              ))}
            </ul>
          </section>
          <section aria-label={t('advancedWizard.source')} className="lf-advanced-wizard__source">
            {file ? (
              <>
                <h3><code>{file.path}</code></h3>
                <pre tabIndex={0} aria-label={t('advancedWizard.sourceOf', { path: file.path })}>{file.contents}</pre>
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
          ) : null}
        </div>
        <p className="lf-advanced-wizard__hint">{t('advancedWizard.validateHint')}</p>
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

      <div className="lf-advanced-wizard__actions">
        <Button variant="secondary" onPress={() => { useNewProjectWizardStore.getState().close(); }}>{t('newProjectWizard.cancel')}</Button>
        <Button variant="primary" isDisabled={!canCreate} onPress={() => { void handleCreate(); }}>
          {creating ? t('newProjectWizard.creating') : t('advancedWizard.create')}
        </Button>
      </div>
    </div>
  );
}
