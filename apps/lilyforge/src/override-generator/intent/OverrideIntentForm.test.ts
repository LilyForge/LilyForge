// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { type OverrideIntentFormState } from './OverrideIntentForm.js';
import { resolveIntentForm } from './resolveIntentForm.js';

describe('resolveIntentForm', () => {
  it('resolves a bool value from the "true"/"false" select', () => {
    const state: OverrideIntentFormState = { valueKind: 'bool', rawValue: 'true', intent: 'single-object' };
    expect(resolveIntentForm(state).desiredValue).toEqual({ kind: 'bool', value: true });
  });

  it('resolves a number value, defaulting to 0 for an unparseable string', () => {
    const numeric: OverrideIntentFormState = { valueKind: 'number', rawValue: '1.5', intent: 'single-object' };
    expect(resolveIntentForm(numeric).desiredValue).toEqual({ kind: 'number', value: 1.5 });

    const empty: OverrideIntentFormState = { valueKind: 'number', rawValue: '', intent: 'single-object' };
    expect(resolveIntentForm(empty).desiredValue).toEqual({ kind: 'number', value: 0 });
  });

  it('resolves a symbol/string value verbatim', () => {
    const symbol: OverrideIntentFormState = { valueKind: 'symbol', rawValue: 'red', intent: 'single-object' };
    expect(resolveIntentForm(symbol).desiredValue).toEqual({ kind: 'symbol', value: 'red' });

    const str: OverrideIntentFormState = { valueKind: 'str', rawValue: 'hello', intent: 'single-object' };
    expect(resolveIntentForm(str).desiredValue).toEqual({ kind: 'str', value: 'hello' });
  });

  it('carries the explicitly chosen intent through unchanged — never inferred', () => {
    const state: OverrideIntentFormState = {
      valueKind: 'symbol',
      rawValue: 'red',
      intent: 'context-remainder',
    };
    expect(resolveIntentForm(state).intent).toEqual({ kind: 'context-remainder' });
  });
});
