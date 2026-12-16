// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { coerce, compareVersions, optionKind, parseAs, satisfies } from './manifestFields.js';

describe('satisfies', () => {
  it('accepts the requirement that names no version at all', () => {
    expect(satisfies('newest', '2.24.4')).toBe(true);
    expect(satisfies('NEWEST', '2.24.4')).toBe(true);
    expect(satisfies('', '2.24.4')).toBe(true);
  });

  it('treats an exact spelling as naming its series', () => {
    expect(satisfies('2.24', '2.24.4')).toBe(true);
    expect(satisfies('2.24.4', '2.24.4')).toBe(true);
    expect(satisfies('2.24', '2.26.0')).toBe(false);
    // Not a prefix match on the raw string: `2.2` must not accept `2.24`.
    expect(satisfies('2.2', '2.24.4')).toBe(false);
  });

  it('compares a floor numerically, not lexically', () => {
    expect(satisfies('>=2.24', '2.24.0')).toBe(true);
    expect(satisfies('>=2.24', '2.26.0')).toBe(true);
    expect(satisfies('>=2.26', '2.24.4')).toBe(false);
    // The case a string comparison gets wrong: "2.9" > "2.10" lexically.
    expect(satisfies('>=2.9', '2.10.0')).toBe(true);
    expect(satisfies('>= 2.24', '2.24.4')).toBe(true);
  });

  it('answers true for a spelling it does not understand, rather than warning wrongly', () => {
    // `lilytool::VersionRequirement` may spell things this presentation helper does not model;
    // a red chip beside a perfectly good manifest is worse than no chip.
    expect(satisfies('^2.24', '2.24.4')).toBe(true);
    expect(satisfies('anything at all', '2.24.4')).toBe(true);
  });
});

describe('compareVersions', () => {
  it('compares component by component and pads the shorter side', () => {
    expect(compareVersions('2.24', '2.24.0')).toBe(0);
    expect(compareVersions('2.24.1', '2.24')).toBe(1);
    expect(compareVersions('2.10', '2.9')).toBe(1);
  });
});

describe('optionKind', () => {
  it('names the three shapes this editor models', () => {
    expect(optionKind(true)).toBe('flag');
    expect(optionKind(3)).toBe('number');
    expect(optionKind('x')).toBe('text');
  });

  it('reports anything else as other, so it is shown rather than rewritten', () => {
    expect(optionKind([1, 2])).toBe('other');
    expect(optionKind({ a: 1 })).toBe('other');
    expect(optionKind(null)).toBe('other');
  });
});

describe('coerce', () => {
  it('keeps what survives a change of shape', () => {
    expect(coerce(2, 'flag')).toBe(true);
    expect(coerce(0, 'flag')).toBe(false);
    expect(coerce(true, 'number')).toBe(1);
    expect(coerce('3.5', 'number')).toBe(3.5);
    expect(coerce(3.5, 'text')).toBe('3.5');
  });

  it('never produces a value TOML cannot hold', () => {
    expect(coerce('not a number', 'number')).toBe(0);
    expect(Number.isNaN(coerce('nope', 'number'))).toBe(false);
  });
});

describe('parseAs', () => {
  it('parses each shape from its own typed edit', () => {
    expect(parseAs('true', 'flag')).toBe(true);
    expect(parseAs('TRUE', 'flag')).toBe(true);
    expect(parseAs('anything else', 'flag')).toBe(false);
    expect(parseAs('4', 'number')).toBe(4);
    expect(parseAs('hello', 'text')).toBe('hello');
  });

  it('leaves a shape it does not model as the text it was given', () => {
    expect(parseAs('[1, 2]', 'other')).toBe('[1, 2]');
  });
});
