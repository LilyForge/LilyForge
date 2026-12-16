// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { buildOperation, revision, visibleParameters, type OperationInfo } from './transformRequest.js';

const TRANSPOSE: OperationInfo = {
  id: 'transpose',
  family: 'pitch',
  title: 'Transpose',
  target: 'selection',
  'preserves-meaning': false,
  parameters: [
    { name: 'from', kind: 'pitch', required: true, choices: [], label: 'From' },
    { name: 'to', kind: 'pitch', required: true, choices: [], label: 'To' },
  ],
};

const WRAP: OperationInfo = {
  id: 'wrap',
  family: 'structure',
  title: 'Wrap',
  target: 'selection',
  'preserves-meaning': true,
  parameters: [
    { name: 'scaffold', kind: 'choice', required: true, choices: ['relative', 'transpose', 'repeat', 'tag', 'voice', 'context'], label: 'Scaffold' },
    { name: 'reference', kind: 'pitch', required: false, choices: [], label: 'Reference' },
    { name: 'from', kind: 'pitch', required: false, choices: [], label: 'From' },
    { name: 'to', kind: 'pitch', required: false, choices: [], label: 'To' },
    { name: 'kind', kind: 'text', required: false, choices: [], label: 'Kind' },
    { name: 'count', kind: 'count', required: false, choices: [], label: 'Count' },
    { name: 'name', kind: 'text', required: false, choices: [], label: 'Name' },
    { name: 'context', kind: 'text', required: false, choices: [], label: 'Context' },
  ],
};

describe('buildOperation', () => {
  it('names what is missing or malformed, and builds nothing until it is fixed', () => {
    expect(buildOperation(TRANSPOSE, {})).toEqual({
      operation: null,
      problems: { from: 'transform.problem.required', to: 'transform.problem.required' },
    });
    expect(buildOperation(TRANSPOSE, { from: 'c', to: '4d' }).problems).toEqual({ to: 'transform.problem.pitch' });
    expect(buildOperation(TRANSPOSE, { from: ' c ', to: "es'" })).toEqual({
      operation: { operation: 'transpose', from: 'c', to: "es'" },
      problems: {},
    });
  });

  it('shows and requires only the chosen scaffold’s parameters, nested under `scaffold`', () => {
    expect(visibleParameters(WRAP, { scaffold: 'repeat' }).map((parameter) => [parameter.name, parameter.required])).toEqual([
      ['scaffold', true],
      ['kind', true],
      ['count', true],
    ]);
    expect(buildOperation(WRAP, { scaffold: 'repeat', kind: 'volta', count: 'two' }).problems).toEqual({ count: 'transform.problem.count' });
    expect(buildOperation(WRAP, { scaffold: 'repeat', kind: 'volta', count: '2', name: 'ignored' }).operation).toEqual({
      operation: 'wrap',
      scaffold: { scaffold: 'repeat', kind: 'volta', count: 2 },
    });
    expect(buildOperation(WRAP, { scaffold: 'voice' }).operation).toEqual({ operation: 'wrap', scaffold: { scaffold: 'voice' } });
  });
});

describe('revision', () => {
  it('is lilyparse::transform::revision, over UTF-8 bytes', () => {
    // Pinned in `crates/lilyparse/src/transform/tests.rs` for the empty text; the second value is
    // the same FNV-1a over a text with a two-byte character.
    expect(revision('')).toBe('cbf29ce484222325');
    expect(revision('{ c4 é }\n')).toBe('7a6b37c736c0b9a2');
  });
});
