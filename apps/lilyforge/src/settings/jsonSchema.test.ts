// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import {
  resolveNode,
  isConstEnum,
  isObjectSchema,
  isNullableString,
  isPlainString,
  isNumber,
  isBoolean,
  getValueAtPath,
  type JsonSchemaNode,
  type JsonSchemaDocument,
} from './jsonSchema.js';

const logLevelNode: JsonSchemaNode = {
  oneOf: [
    { const: 'info', type: 'string' },
    { const: 'debug', type: 'string' },
  ],
};
const logFileNode: JsonSchemaNode = { type: ['string', 'null'] };
const logConfigNode: JsonSchemaNode = {
  type: 'object',
  properties: {
    level: { $ref: '#/$defs/LogLevel' },
    file: logFileNode,
  },
};
const positionEncodingNode: JsonSchemaNode = {
  oneOf: [{ const: 'utf-8', type: 'string' }, { const: 'utf-16', type: 'string' }],
};
const logPropertyNode: JsonSchemaNode = { $ref: '#/$defs/LogConfig', description: 'Logging.' };

const doc: JsonSchemaDocument = {
  type: 'object',
  properties: {
    log: logPropertyNode,
    position_encoding: { $ref: '#/$defs/PositionEncoding' },
  },
  $defs: {
    LogConfig: logConfigNode,
    LogLevel: logLevelNode,
    PositionEncoding: positionEncodingNode,
  },
};

describe('resolveNode', () => {
  it('follows a $ref into $defs', () => {
    const resolved = resolveNode(logPropertyNode, doc);
    expect(isObjectSchema(resolved)).toBe(true);
  });

  it('returns a non-$ref node unchanged', () => {
    const node = { type: 'string' };
    expect(resolveNode(node, doc)).toBe(node);
  });

  it('an unresolvable $ref degrades to the ref node itself rather than throwing', () => {
    const node = { $ref: '#/$defs/DoesNotExist' };
    expect(resolveNode(node, doc)).toBe(node);
  });
});

describe('shape predicates', () => {
  it('isConstEnum recognises a oneOf of bare string consts', () => {
    const level = resolveNode(logConfigNode.properties?.level ?? {}, doc);
    expect(isConstEnum(level)).toBe(true);
  });

  it('isConstEnum rejects a plain object schema', () => {
    expect(isConstEnum(logConfigNode)).toBe(false);
  });

  it('isNullableString recognises type: [string, null]', () => {
    expect(isNullableString(logFileNode)).toBe(true);
    expect(isNullableString({ type: 'string' })).toBe(false);
  });

  it('isPlainString/isNumber/isBoolean distinguish leaf types', () => {
    expect(isPlainString({ type: 'string' })).toBe(true);
    expect(isNumber({ type: 'integer' })).toBe(true);
    expect(isNumber({ type: 'number' })).toBe(true);
    expect(isBoolean({ type: 'boolean' })).toBe(true);
    expect(isBoolean({ type: 'string' })).toBe(false);
  });
});

describe('getValueAtPath', () => {
  const value = { log: { level: 'debug', file: null }, watcher: { debounce_ms: 200 } };

  it('resolves a nested dotted path', () => {
    expect(getValueAtPath(value, 'log.level')).toBe('debug');
    expect(getValueAtPath(value, 'watcher.debounce_ms')).toBe(200);
  });

  it('returns undefined for a path that does not exist, rather than throwing', () => {
    expect(getValueAtPath(value, 'nonexistent.key')).toBeUndefined();
    expect(getValueAtPath(value, 'log.level.too.deep')).toBeUndefined();
  });
});
