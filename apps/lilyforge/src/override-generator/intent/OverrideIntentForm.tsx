// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The desired value and the scope — always an explicit
 * user choice, never inferred from the click that opened this dialog ("the UI does not infer this
 * from the click", `EditIntentDto`'s own doc). Only carries data the parent already holds as
 * controlled state; it decides nothing about what the eventual override looks like — that is
 * entirely `grobtrace::override_gen::propose`'s job, once `OverrideDialog` sends this form's
 * output to `trace/propose`.
 *
 * `EditIntentDto::Range` is intentionally not offered here: it needs a start/end moment picker
 * this pass did not build, and `apps/lilyforge-cli`'s own `grob override --intent range` is
 * refused for the identical reason (`docs/BRIDGE-PROTOCOL.md` §8 records both gaps together) — a
 * disclosed follow-up, not a silent omission.
 */

import { useTranslation } from 'react-i18next';
import type { tracePropose } from '@lilyforge/lilybridge-client';
import { Select, type SelectOption } from '../../design-system/primitives/index.js';
import './OverrideIntentForm.css';

export type DesiredValueKind = 'bool' | 'number' | 'symbol' | 'str';

export interface OverrideIntentFormState {
  valueKind: DesiredValueKind;
  /** The raw text field value — parsed into the real `DesiredValueDto` only when the form is
   * submitted (`OverrideDialog`'s own job), so an in-progress, not-yet-valid number never blocks
   * typing. */
  rawValue: string;
  intent: Exclude<tracePropose.EditIntentDto['kind'], 'range'>;
}

export interface OverrideIntentFormProps {
  state: OverrideIntentFormState;
  onChange: (state: OverrideIntentFormState) => void;
}

const VALUE_KINDS: DesiredValueKind[] = ['bool', 'number', 'symbol', 'str'];
const INTENTS: Exclude<tracePropose.EditIntentDto['kind'], 'range'>[] = [
  'single-object',
  'single-moment',
  'context-remainder',
  'context-definition',
];

export function OverrideIntentForm({ state, onChange }: OverrideIntentFormProps): React.JSX.Element {
  const { t } = useTranslation();

  const valueKindOptions: SelectOption[] = VALUE_KINDS.map((kind) => ({
    id: kind,
    label: t(`overrideGenerator.valueKind.${kind}`),
  }));
  const intentOptions: SelectOption[] = INTENTS.map((intent) => ({
    id: intent,
    label: t(`overrideGenerator.intent.${intent}`),
  }));

  return (
    <div className="lf-override-intent-form">
      <Select
        label={t('overrideGenerator.valueKindLabel')}
        items={valueKindOptions}
        value={state.valueKind}
        onChange={(key) => {
          onChange({ ...state, valueKind: String(key) as DesiredValueKind });
        }}
      />
      {state.valueKind === 'bool' ? (
        <Select
          label={t('overrideGenerator.valueLabel')}
          items={[
            { id: 'true', label: t('overrideGenerator.true') },
            { id: 'false', label: t('overrideGenerator.false') },
          ]}
          value={state.rawValue || 'true'}
          onChange={(key) => {
            onChange({ ...state, rawValue: String(key) });
          }}
        />
      ) : (
        <label className="lf-override-intent-form__field">
          {t('overrideGenerator.valueLabel')}
          <input
            type={state.valueKind === 'number' ? 'number' : 'text'}
            value={state.rawValue}
            onChange={(event) => {
              onChange({ ...state, rawValue: event.target.value });
            }}
          />
        </label>
      )}
      <Select
        label={t('overrideGenerator.intentLabel')}
        items={intentOptions}
        value={state.intent}
        onChange={(key) => {
          onChange({
            ...state,
            intent: String(key) as Exclude<tracePropose.EditIntentDto['kind'], 'range'>,
          });
        }}
      />
    </div>
  );
}
