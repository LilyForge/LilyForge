// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  addInstrument,
  groupItems,
  moveItem,
  normalize,
  removeItem,
  scoreRows,
  ungroup,
  updateGroup,
  updateInstrument,
  type InstrumentSpec,
  type Spec,
} from './ensembleEditing.js';

function instrument(id: string): InstrumentSpec {
  return { id, name: id };
}

function spec(ids: string[], extra: Partial<Spec> = {}): Spec {
  return { 'spec-version': 1, instruments: ids.map(instrument), ...extra };
}

function tree(value: Spec): string[] {
  return scoreRows(value).map((row) => `${'  '.repeat(row.depth)}${row.id}`);
}

describe('ensembleEditing', () => {
  it('writes the order Rust derives: each group where its first instrument is declared', () => {
    const value = spec(['timpani', 'flute', 'violin', 'oboe'], {
      groups: [{ id: 'winds', kind: 'bracket', members: ['oboe', 'flute'] }],
    });
    expect(normalize(value).order).toEqual(['timpani', 'winds', 'violin']);
    expect(tree(value)).toEqual(['timpani', 'winds', '  oboe', '  flute', 'violin']);
    // An explicit order is the person's, and is kept.
    expect(normalize({ ...value, order: ['violin', 'winds', 'timpani'] }).order).toEqual(['violin', 'winds', 'timpani']);
  });

  it('adds an instrument at the end with an id no item has', () => {
    let value = addInstrument(spec(['violin']), instrument('violin'));
    value = addInstrument(value, instrument('violin'));
    expect(value.instruments?.map((i) => i.id)).toEqual(['violin', 'violin-2', 'violin-3']);
    expect(value.order).toEqual(['violin', 'violin-2', 'violin-3']);
  });

  it('moves an item only among its siblings', () => {
    const value = spec(['a', 'b', 'c'], { groups: [{ id: 'g', members: ['b', 'c'] }] });
    expect(tree(moveItem(value, 'c', -1))).toEqual(['a', 'g', '  c', '  b']);
    expect(tree(moveItem(value, 'g', -1))).toEqual(['g', '  b', '  c', 'a']);
    expect(tree(moveItem(value, 'b', -1))).toEqual(tree(value));
  });

  it('groups siblings in place, nests groups, and refuses items from different parents', () => {
    const flat = spec(['flute', 'oboe', 'violin', 'viola', 'cello']);
    const strings = groupItems(flat, ['violin', 'viola'], 'bracket');
    expect(tree(strings)).toEqual(['flute', 'oboe', 'group', '  violin', '  viola', 'cello']);

    const nested = groupItems(strings, ['group', 'cello'], 'bracket');
    expect(tree(nested)).toEqual(['flute', 'oboe', 'group-2', '  group', '    violin', '    viola', '  cello']);

    expect(groupItems(nested, ['flute', 'violin'], 'brace')).toEqual(normalize(nested));
  });

  it('ungroups into the group’s place and removes an instrument from every reference', () => {
    const value = groupItems(spec(['a', 'b', 'c', 'd']), ['b', 'c'], 'choir');
    expect(tree(ungroup(value, 'group'))).toEqual(['a', 'b', 'c', 'd']);
    expect(tree(removeItem(value, 'group'))).toEqual(['a', 'b', 'c', 'd']);

    const removed = removeItem(value, 'b');
    expect(tree(removed)).toEqual(['a', 'group', '  c', 'd']);
    expect(removed.instruments?.map((i) => i.id)).toEqual(['a', 'c', 'd']);
  });

  it('renames keep every membership and the order consistent', () => {
    const value = groupItems(spec(['violin', 'viola']), ['violin', 'viola'], 'bracket');
    const instrumentRenamed = updateInstrument(value, 'violin', { id: 'violin-1', name: 'Violin I' });
    expect(tree(instrumentRenamed)).toEqual(['group', '  violin-1', '  viola']);
    expect(instrumentRenamed.instruments?.[0]?.name).toBe('Violin I');

    const groupRenamed = updateGroup(instrumentRenamed, 'group', { id: 'strings', kind: 'brace' });
    expect(tree(groupRenamed)).toEqual(['strings', '  violin-1', '  viola']);
    expect(groupRenamed.groups?.[0]?.kind).toBe('brace');
  });
});
