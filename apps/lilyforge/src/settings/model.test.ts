// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { TFunction } from 'i18next';

import { categoryHasChanges, entriesFor, inferredEntry, leafKeys, matches, nodeAt, originOf } from './model.js';
import type { JsonSchemaDocument } from './jsonSchema.js';

const t = ((key: string) => key) as unknown as TFunction;

const schema: JsonSchemaDocument = {
  type: 'object',
  properties: {
    editor: { $ref: '#/$defs/Editor' },
    toolchain: { type: 'object', properties: { targets: { type: 'object' } } },
    experiment: { type: 'object', properties: { enabled: { type: 'boolean', description: 'Turns it on.\n\nMore.' } } },
  },
  $defs: {
    Editor: {
      type: 'object',
      properties: {
        'font-size': { type: 'integer', minimum: 6, maximum: 72 },
        mode: { oneOf: [{ const: 'a' }, { const: 'b' }] },
      },
    },
  },
};

describe('settings model', () => {
  it('walks the schema to its leaf keys, through references, treating a map as a leaf', () => {
    expect(leafKeys(schema)).toEqual(['editor.font-size', 'editor.mode', 'toolchain.targets', 'experiment.enabled']);
    expect(nodeAt(schema, 'editor.font-size')).toMatchObject({ minimum: 6 });
  });

  it('shows a setting the registry does not know under Other, with a control its schema suggests', () => {
    const entries = entriesFor(schema);
    const unknown = entries.filter((entry) => entry.category === 'other');
    expect(unknown.map((entry) => entry.key)).toEqual(['editor.mode', 'experiment.enabled']);
    expect(inferredEntry('experiment.enabled', nodeAt(schema, 'experiment.enabled'))).toMatchObject({
      control: { kind: 'switch' },
    });
    expect(inferredEntry('editor.mode', nodeAt(schema, 'editor.mode')).control).toMatchObject({ kind: 'select' });
    expect(inferredEntry('x', { type: 'integer', minimum: 1 }).control).toMatchObject({ kind: 'stepper', min: 1 });
    expect(unknown[1]?.help?.(t)).toBe('Turns it on.');
  });

  it('reports the highest layer below a map key, and the default when nobody set it', () => {
    const origins = [
      { key: 'toolchain.targets.a@b', layer: 'user' },
      { key: 'toolchain.targets.c@d', layer: 'workspace' },
      { key: 'editor.font-size', layer: 'user' },
    ] as const;
    expect(originOf([...origins], 'toolchain.targets')).toBe('workspace');
    expect(originOf([...origins], 'editor.font-size')).toBe('user');
    expect(originOf([...origins], 'editor.tab-size')).toBe('default');
    expect(categoryHasChanges('editor', entriesFor(null), [...origins])).toBe(true);
    expect(categoryHasChanges('playback', entriesFor(null), [...origins])).toBe(false);
  });

  it('matches a search without regard to case or accents', () => {
    const [entry] = entriesFor(schema).filter((candidate) => candidate.key === 'experiment.enabled');
    expect(entry && matches(entry, 'EXPÉRIMENT', t)).toBe(true);
    expect(entry && matches(entry, 'nothing', t)).toBe(false);
  });
});
