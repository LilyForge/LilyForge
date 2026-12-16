// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The small subset of JSON Schema (2020-12) the Settings dialog walks (`model.ts`) — exactly what `schemars`
 * emits for a `#[derive(JsonSchema)]` Rust struct/enum:
 * `$ref`/`$defs` indirection, `properties` for an object, `oneOf` of `const` for a C-like enum,
 * and the `type`/`minimum`/`maximum` a leaf value needs. Not a general-purpose JSON Schema
 * library — `lilycore::config::CoreConfig`'s schema is the only input this ever sees, and this
 * only needs to understand the shapes that type's own `schemars` output actually takes.
 */

export interface JsonSchemaNode {
  type?: string | string[];
  $ref?: string;
  oneOf?: JsonSchemaNode[];
  const?: string | number | boolean;
  properties?: Record<string, JsonSchemaNode>;
  description?: string;
  default?: unknown;
  minimum?: number;
  maximum?: number;
  title?: string;
}

export interface JsonSchemaDocument extends JsonSchemaNode {
  $defs?: Record<string, JsonSchemaNode>;
}

/** Follow one `$ref` (`"#/$defs/Name"`) to the node it names, or return `node` unchanged if it is
 * not a `$ref` at all. Schemars never nests refs inside refs for this crate's own types, so one
 * hop is enough — deliberately not a general resolver. */
export function resolveNode(node: JsonSchemaNode, doc: JsonSchemaDocument): JsonSchemaNode {
  if (!node.$ref) {
    return node;
  }
  const name = node.$ref.replace('#/$defs/', '');
  return doc.$defs?.[name] ?? node;
}

/** Whether every branch of a `oneOf` is a bare string `const` — a C-like enum, schemars' own
 * shape for a fieldless Rust enum (`LogLevel`, `PositionEncoding`, …). */
export function isConstEnum(node: JsonSchemaNode): node is JsonSchemaNode & { oneOf: JsonSchemaNode[] } {
  return Array.isArray(node.oneOf) && node.oneOf.every((branch) => typeof branch.const === 'string');
}

export function isObjectSchema(node: JsonSchemaNode): boolean {
  return node.properties !== undefined;
}

function typeIncludes(node: JsonSchemaNode, type: string): boolean {
  return node.type === type || (Array.isArray(node.type) && node.type.includes(type));
}

export function isNullableString(node: JsonSchemaNode): boolean {
  return typeIncludes(node, 'string') && (node.type === 'string' ? false : Array.isArray(node.type) && node.type.includes('null'));
}

export function isPlainString(node: JsonSchemaNode): boolean {
  return node.type === 'string';
}

export function isNumber(node: JsonSchemaNode): boolean {
  return typeIncludes(node, 'integer') || typeIncludes(node, 'number');
}

export function isBoolean(node: JsonSchemaNode): boolean {
  return typeIncludes(node, 'boolean');
}

/** Read the value at a dotted path (`"log.level"`) out of a nested resolved-settings object,
 * mirroring `lilycore::config`'s own dotted-key convention. */
export function getValueAtPath(value: unknown, path: string): unknown {
  return path.split('.').reduce<unknown>((current, segment) => {
    if (current === null || current === undefined || typeof current !== 'object') {
      return undefined;
    }
    return (current as Record<string, unknown>)[segment];
  }, value);
}
