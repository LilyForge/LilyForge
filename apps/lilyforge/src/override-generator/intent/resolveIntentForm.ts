// SPDX-License-Identifier: GPL-3.0-or-later

import type { tracePropose } from '@lilyforge/lilybridge-client';
import type { OverrideIntentFormState } from './OverrideIntentForm.js';

/** `OverrideIntentFormState` -> the real `DesiredValueDto`/`EditIntentDto` pair `trace/propose`
 * expects — the one place this module turns free text into a typed value, never sent anywhere
 * else in a still-being-typed form. */
export function resolveIntentForm(
  state: OverrideIntentFormState,
): { desiredValue: tracePropose.DesiredValueDto; intent: tracePropose.EditIntentDto } {
  const desiredValue: tracePropose.DesiredValueDto =
    state.valueKind === 'bool'
      ? { kind: 'bool', value: state.rawValue === 'true' }
      : state.valueKind === 'number'
        ? { kind: 'number', value: Number.parseFloat(state.rawValue) || 0 }
        : { kind: state.valueKind, value: state.rawValue };

  const intent: tracePropose.EditIntentDto = { kind: state.intent };
  return { desiredValue, intent };
}
