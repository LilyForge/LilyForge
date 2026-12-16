// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The generic setting controls: one per `SettingControl` kind that needs nothing beyond the value
 * it edits. The ones that need more — installed fonts, audio devices, the theme's previews, target
 * bindings — have their own modules.
 *
 * Every control writes when an edit is *finished*, not per keystroke: a path or a profile name is
 * committed on Enter or when focus leaves it, a number when it is stepped or committed, a slider
 * when it is released. A setting is a file write and a validation, and a half-typed path is not a
 * value anyone meant to save.
 */

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  Button as AriaButton,
  Group,
  Input as AriaInput,
  NumberField,
  Slider,
  SliderOutput,
  SliderThumb,
  SliderTrack,
  TextField,
} from 'react-aria-components';

import { pickSettingFile, pickSettingFolder } from '../bridge/dialog.js';
import { Button, SegmentedControl, Select, Switch } from '../design-system/primitives/index.js';
import { log } from '../log.js';
import { formatDecibels } from '../playback/playbackStore.js';
import type { SettingControl, SettingEntry } from './registry.js';

export interface ControlProps {
  entry: SettingEntry;
  /** The resolved value. */
  value: unknown;
  /** Write a new value at the current scope. Resolves `false` when the backend refuses it. */
  onCommit: (value: unknown) => Promise<boolean>;
  /** Remove the value at the current scope. */
  onReset: () => Promise<boolean>;
}

type Kind<K extends SettingControl['kind']> = Extract<SettingControl, { kind: K }>;

export function SwitchControl({ entry, value, onCommit }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'switch'>;
  const selected = control.on === undefined ? value === true : value === control.on;
  return (
    <Switch
      aria-label={entry.label(t)}
      isSelected={selected}
      onChange={(next) => {
        void onCommit(control.on === undefined ? next : next ? control.on : control.off);
      }}
    />
  );
}

export function SelectControl({ entry, value, onCommit }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'select'>;
  return (
    <Select
      variant="bare"
      className="lf-setting__select"
      label={entry.label(t)}
      items={control.options.map((option) => ({ id: String(option.value), label: option.label(t) }))}
      value={typeof value === 'string' || typeof value === 'number' ? String(value) : undefined}
      onChange={(key) => {
        const option = control.options.find((candidate) => String(candidate.value) === String(key));
        if (option) void onCommit(option.value);
      }}
    />
  );
}

export function SegmentedSettingControl({ entry, value, onCommit }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'segmented'>;
  return (
    <SegmentedControl
      aria-label={entry.label(t)}
      options={control.options.map((option) => ({ id: String(option.value), label: option.label(t) }))}
      value={typeof value === 'string' || typeof value === 'number' ? String(value) : ''}
      onChange={(next) => {
        const option = control.options.find((candidate) => String(candidate.value) === next);
        if (option) void onCommit(option.value);
      }}
    />
  );
}

export function StepperControl({ entry, value, onCommit }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'stepper'>;
  return (
    <div className="lf-setting__stepper">
      <NumberField
        aria-label={entry.label(t)}
        minValue={control.min}
        maxValue={control.max}
        step={control.step}
        value={typeof value === 'number' ? value : Number.NaN}
        formatOptions={{ useGrouping: false }}
        onChange={(next) => {
          if (Number.isFinite(next) && next !== value) void onCommit(next);
        }}
      >
        <Group className="lf-setting__stepper-group">
          <AriaButton slot="decrement" className="lf-setting__stepper-button">
            −
          </AriaButton>
          <AriaInput className="lf-setting__stepper-input" />
          <AriaButton slot="increment" className="lf-setting__stepper-button">
            +
          </AriaButton>
        </Group>
      </NumberField>
      {control.unit ? <span className="lf-setting__unit">{control.unit(t)}</span> : null}
    </div>
  );
}

export function SliderControl({ entry, value, onCommit }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'slider'>;
  const committed = typeof value === 'number' ? value : control.min;
  const [dragging, setDragging] = useState<number | null>(null);
  return (
    <Slider
      className="lf-setting__slider"
      aria-label={entry.label(t)}
      minValue={control.min}
      maxValue={control.max}
      step={control.step}
      value={dragging ?? committed}
      onChange={setDragging}
      onChangeEnd={(next) => {
        setDragging(null);
        if (next !== committed) void onCommit(next);
      }}
    >
      <SliderTrack className="lf-setting__slider-track">
        {({ state }) => (
          <>
            <div className="lf-setting__slider-fill" style={{ width: `${String(state.getThumbPercent(0) * 100)}%` }} />
            <SliderThumb className="lf-setting__slider-thumb" />
          </>
        )}
      </SliderTrack>
      <SliderOutput className="lf-setting__slider-output">
        {({ state }) =>
          control.unit === 'decibels' ? formatDecibels(state.getThumbValue(0)) : `${String(state.getThumbValue(0))} %`
        }
      </SliderOutput>
    </Slider>
  );
}

/** A text value committed on Enter or blur; an empty field resets the setting at this scope. */
function useDraft(value: unknown, onCommit: ControlProps['onCommit'], onReset: ControlProps['onReset']) {
  const current = typeof value === 'string' ? value : '';
  const [draft, setDraft] = useState(current);
  // A write that lands (from here, from another scope or from a file) replaces what is shown:
  // adjusted during render when the committed value changes, not in an effect.
  const [shown, setShown] = useState(current);
  if (shown !== current) {
    setShown(current);
    setDraft(current);
  }
  const commit = (next = draft) => {
    const trimmed = next.trim();
    if (trimmed === current) {
      if (next !== current) setDraft(current);
      return;
    }
    void (trimmed === '' ? onReset() : onCommit(trimmed)).then((ok) => {
      if (!ok) setDraft(current);
    });
  };
  return { draft, setDraft, commit };
}

export function TextControl({ entry, value, onCommit, onReset }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'text'>;
  const { draft, setDraft, commit } = useDraft(value, onCommit, onReset);
  return (
    <TextField aria-label={entry.label(t)} value={draft} onChange={setDraft} className="lf-setting__text">
      <AriaInput
        className="lf-setting__input"
        placeholder={control.placeholder?.(t)}
        spellCheck={false}
        onBlur={() => { commit(); }}
        onKeyDown={(event) => {
          if (event.key === 'Enter') commit();
        }}
      />
    </TextField>
  );
}

export function PathControl({ entry, value, onCommit, onReset }: ControlProps) {
  const { t } = useTranslation();
  const control = entry.control as Kind<'path'>;
  const { draft, setDraft, commit } = useDraft(value, onCommit, onReset);
  return (
    <div className="lf-setting__path">
      <TextField aria-label={entry.label(t)} value={draft} onChange={setDraft} className="lf-setting__text">
        <AriaInput
          className="lf-setting__input lf-setting__input--mono"
          placeholder={t('settings.path.none')}
          spellCheck={false}
          onBlur={() => { commit(); }}
          onKeyDown={(event) => {
            if (event.key === 'Enter') commit();
          }}
        />
      </TextField>
      <Button
        variant="secondary"
        size="sm"
        onPress={() => {
          const pick = control.pick === 'folder' ? pickSettingFolder() : pickSettingFile(control.extensions);
          void pick
            .then((chosen) => {
              if (chosen) {
                setDraft(chosen);
                commit(chosen);
              }
            })
            .catch((error: unknown) => {
              log.warn('settings', 'the file dialog could not open', error);
            });
        }}
      >
        {t('settings.path.browse')}
      </Button>
    </div>
  );
}
