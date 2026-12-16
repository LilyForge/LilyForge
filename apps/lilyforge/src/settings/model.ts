// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The Settings dialog's decisions that are not drawing: which settings exist, which are shown
 * where, what a search finds, and what a row says about who set a value.
 */

import type { TFunction } from 'i18next';
import type { settings } from '@lilyforge/lilybridge-client';

import {
  isBoolean,
  isConstEnum,
  isNumber,
  isObjectSchema,
  resolveNode,
  type JsonSchemaDocument,
  type JsonSchemaNode,
} from './jsonSchema.js';
import { CATEGORIES, SETTINGS, type CategoryId, type SettingControl, type SettingEntry } from './registry.js';

/** Every leaf setting key in the schema, in schema order. `toolchain.targets` is a map of target
 * bindings rather than a group of settings, so an object without declared properties is a leaf. */
export function leafKeys(schema: JsonSchemaDocument): string[] {
  const keys: string[] = [];
  const walk = (node: JsonSchemaNode, path: string) => {
    const resolved = resolveNode(node, schema);
    if (isObjectSchema(resolved) && Object.keys(resolved.properties ?? {}).length > 0) {
      for (const [key, child] of Object.entries(resolved.properties ?? {})) {
        walk(child, path ? `${path}.${key}` : key);
      }
      return;
    }
    if (path) {
      keys.push(path);
    }
  };
  walk(schema, '');
  return keys;
}

/** The schema node for a dotted key. */
export function nodeAt(schema: JsonSchemaDocument, key: string): JsonSchemaNode | undefined {
  let node: JsonSchemaNode | undefined = schema;
  for (const segment of key.split('.')) {
    node = node ? resolveNode(node, schema).properties?.[segment] : undefined;
  }
  return node ? resolveNode(node, schema) : undefined;
}

/**
 * An entry for a setting the registry does not know yet, shown under **Other** with a control its
 * schema suggests. The label is the key itself: honest, and a reminder that the entry is missing.
 */
export function inferredEntry(key: string, node: JsonSchemaNode | undefined): SettingEntry {
  let control: SettingControl = { kind: 'text' };
  if (node && isBoolean(node)) {
    control = { kind: 'switch' };
  } else if (node && isConstEnum(node)) {
    control = {
      kind: 'select',
      options: node.oneOf.map((branch) => ({ value: String(branch.const), label: () => String(branch.const) })),
    };
  } else if (node && isNumber(node)) {
    control = {
      kind: 'stepper',
      min: node.minimum ?? Number.MIN_SAFE_INTEGER,
      max: node.maximum ?? Number.MAX_SAFE_INTEGER,
      step: 1,
    };
  }
  return {
    key,
    category: 'other',
    section: (t: TFunction) => t('settings.sections.uncatalogued'),
    label: () => key,
    help: () => node?.description?.split('\n\n')[0] ?? '',
    control,
  };
}

/** Every entry the dialog shows: the registry's, then an inferred one for each unknown key. */
export function entriesFor(schema: JsonSchemaDocument | null): SettingEntry[] {
  if (!schema) {
    return [...SETTINGS];
  }
  const known = new Set(SETTINGS.map((entry) => entry.key));
  const unknown = leafKeys(schema)
    .filter((key) => !known.has(key))
    .map((key) => inferredEntry(key, nodeAt(schema, key)));
  return [...SETTINGS, ...unknown];
}

/** The categories worth listing: every one with an entry, plus keyboard shortcuts, which has none. */
export function visibleCategories(entries: readonly SettingEntry[]) {
  return CATEGORIES.filter(
    (category) => category.id === 'keybindings' || entries.some((entry) => entry.category === category.id),
  );
}

/** Whether `entry` matches a search, by its label, help or key, without regard to case or accents. */
export function matches(entry: SettingEntry, query: string, t: TFunction): boolean {
  const wanted = fold(query.trim());
  if (!wanted) {
    return true;
  }
  return [entry.label(t), entry.help?.(t) ?? '', entry.key].some((text) => fold(text).includes(wanted));
}

function fold(text: string): string {
  return text.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase();
}

/**
 * The layer that supplied `key`, or `default`. A map setting (`toolchain.targets`) is set when any
 * key below it is, and reports the highest layer among them.
 */
export function originOf(origins: readonly settings.SettingOriginDto[], key: string): string {
  const exact = origins.find((origin) => origin.key === key);
  if (exact) {
    return exact.layer;
  }
  const below = origins.filter((origin) => origin.key.startsWith(`${key}.`));
  const order = ['default', 'user', 'workspace', 'project', 'runtime'];
  return below.reduce(
    (highest, origin) => (order.indexOf(origin.layer) > order.indexOf(highest) ? origin.layer : highest),
    'default',
  );
}

/** Whether any setting of `category` has a value other than its default. */
export function categoryHasChanges(
  category: CategoryId,
  entries: readonly SettingEntry[],
  origins: readonly settings.SettingOriginDto[],
): boolean {
  return entries.some((entry) => entry.category === category && originOf(origins, entry.key) !== 'default');
}
