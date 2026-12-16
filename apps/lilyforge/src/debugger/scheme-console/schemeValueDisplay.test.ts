// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { traceEvalResult } from '@lilyforge/lilybridge-client';
import { schemeLeafDisplay, schemeValueDisplay } from './schemeValueDisplay.js';

describe('schemeValueDisplay', () => {
  it('renders every top-level variant', () => {
    const cases: [traceEvalResult.SchemeValueDto, string][] = [
      [{ kind: 'bool', value: true }, '#t'],
      [{ kind: 'bool', value: false }, '#f'],
      [{ kind: 'integer', value: '42' }, '42'],
      [{ kind: 'rational', value: '1/2' }, '1/2'],
      [{ kind: 'float', value: 1.5 }, '1.5'],
      [{ kind: 'string', value: 'hi' }, '"hi"'],
      [{ kind: 'symbol', value: 'car' }, 'car'],
      [
        { kind: 'list', values: [{ kind: 'integer', value: '1' }, { kind: 'integer', value: '2' }] },
        '(1 2)',
      ],
      [
        {
          kind: 'improper-list',
          values: [{ kind: 'integer', value: '1' }],
          tail: { kind: 'symbol', value: 'x' },
        },
        '(1 . x)',
      ],
      [{ kind: 'grob', display: '#<Grob NoteHead>' }, '#<Grob NoteHead>'],
      [{ kind: 'context', names: ['Voice', 'Staff'] }, 'Voice < Staff'],
      [{ kind: 'context', names: [] }, '(bare context)'],
      [{ kind: 'opaque', type_name: '<foo>', display: 'bar' }, '#<<foo>: bar>'],
      [{ kind: 'truncated' }, '…(truncated)'],
    ];
    for (const [value, expected] of cases) {
      expect(schemeValueDisplay(value)).toBe(expected);
    }
  });

  it('renders a nested list leaf using its own pre-rendered display text', () => {
    const leaf: traceEvalResult.SchemeLeafDto = { kind: 'list', display: 'List([...])', count: 3 };
    expect(schemeLeafDisplay(leaf)).toBe('List([...])');
  });
});
