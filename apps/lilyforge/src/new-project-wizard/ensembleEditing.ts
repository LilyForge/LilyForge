// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Editing an instrumentation specification in the wizard.
 *
 * These functions only rearrange the document a person is building — add, remove, reorder,
 * group, rename. They never decide what a specification *means*: validation, the score tree the
 * generator walks and every generated line come from `project/generate-preview`, which the wizard
 * asks after each edit. Every function is pure and returns a new specification.
 *
 * The one rule mirrored here is where the top level starts, and only once: {@link normalize}
 * writes an explicit `order` in the declaration order Rust would derive (each group where its
 * first instrument is declared), so from then on the order is data the person edits, and Rust
 * refuses any `order` that is incomplete or inconsistent.
 */

import type { projectGenerate } from '@lilyforge/lilybridge-client';

export type Spec = projectGenerate.EnsembleSpec;
export type InstrumentSpec = projectGenerate.InstrumentSpec;
export type GroupSpec = projectGenerate.GroupSpec;
export type GroupKind = NonNullable<GroupSpec['kind']>;

export interface ScoreRow {
  id: string;
  kind: 'instrument' | 'group';
  depth: number;
  /** The group listing this row, or `null` at the top level. */
  parent: string | null;
  /** Its position among its siblings. */
  position: number;
  /** How many siblings it has, itself included. */
  siblings: number;
}

function instruments(spec: Spec): InstrumentSpec[] {
  return spec.instruments ?? [];
}

function groups(spec: Spec): GroupSpec[] {
  return spec.groups ?? [];
}

/** The group that lists `id` as a member, if any. */
export function parentOf(spec: Spec, id: string): string | null {
  return groups(spec).find((group) => group.members.includes(id))?.id ?? null;
}

function rootOf(spec: Spec, id: string): string {
  let root = id;
  const seen = new Set<string>();
  for (let parent = parentOf(spec, root); parent !== null && !seen.has(parent); parent = parentOf(spec, root)) {
    seen.add(parent);
    root = parent;
  }
  return root;
}

/** `spec` with its arrays present and an explicit top-level `order`. */
export function normalize(spec: Spec): Spec {
  const base: Spec = { ...spec, instruments: instruments(spec), groups: groups(spec) };
  if ((spec.order ?? []).length > 0) {
    return { ...base, order: [...(spec.order ?? [])] };
  }
  const order: string[] = [];
  for (const instrument of instruments(base)) {
    const root = rootOf(base, instrument.id);
    if (!order.includes(root)) {
      order.push(root);
    }
  }
  for (const group of groups(base)) {
    if (parentOf(base, group.id) === null && !order.includes(group.id)) {
      order.push(group.id);
    }
  }
  return { ...base, order };
}

function childrenOf(spec: Spec, parent: string | null): string[] {
  if (parent === null) {
    return spec.order ?? [];
  }
  return groups(spec).find((group) => group.id === parent)?.members ?? [];
}

function withChildren(spec: Spec, parent: string | null, children: string[]): Spec {
  if (parent === null) {
    return { ...spec, order: children };
  }
  return {
    ...spec,
    groups: groups(spec).map((group) => (group.id === parent ? { ...group, members: children } : group)),
  };
}

function isGroup(spec: Spec, id: string): boolean {
  return groups(spec).some((group) => group.id === id);
}

/** Every row of the score tree, depth first, as the wizard lists them. */
export function scoreRows(value: Spec): ScoreRow[] {
  const spec = normalize(value);
  const rows: ScoreRow[] = [];
  const visit = (parent: string | null, depth: number, seen: Set<string>): void => {
    const children = childrenOf(spec, parent);
    children.forEach((id, position) => {
      if (seen.has(id)) {
        return;
      }
      const group = isGroup(spec, id);
      rows.push({ id, kind: group ? 'group' : 'instrument', depth, parent, position, siblings: children.length });
      if (group) {
        visit(id, depth + 1, new Set([...seen, id]));
      }
    });
  };
  visit(null, 0, new Set());
  return rows;
}

/** `base`, or `base-2`, `base-3`, … — the first not already an instrument or group id. */
export function uniqueId(spec: Spec, base: string): string {
  const taken = new Set([...instruments(spec).map((i) => i.id), ...groups(spec).map((g) => g.id)]);
  if (!taken.has(base)) {
    return base;
  }
  for (let suffix = 2; ; suffix += 1) {
    const candidate = `${base}-${String(suffix)}`;
    if (!taken.has(candidate)) {
      return candidate;
    }
  }
}

/** Add `instrument` at the end of the score, with an id no other item has. */
export function addInstrument(spec: Spec, instrument: InstrumentSpec): Spec {
  const normalized = normalize(spec);
  const id = uniqueId(normalized, instrument.id);
  return {
    ...normalized,
    instruments: [...instruments(normalized), { ...instrument, id }],
    order: [...(normalized.order ?? []), id],
  };
}

/** Remove an instrument, or dissolve a group into its parent. */
export function removeItem(spec: Spec, id: string): Spec {
  const normalized = normalize(spec);
  if (isGroup(normalized, id)) {
    return ungroup(normalized, id);
  }
  const parent = parentOf(normalized, id);
  const without = withChildren(normalized, parent, childrenOf(normalized, parent).filter((child) => child !== id));
  return { ...without, instruments: instruments(without).filter((instrument) => instrument.id !== id) };
}

/** Move `id` one place up (`-1`) or down (`1`) among its siblings. */
export function moveItem(spec: Spec, id: string, delta: -1 | 1): Spec {
  const normalized = normalize(spec);
  const parent = parentOf(normalized, id);
  const children = [...childrenOf(normalized, parent)];
  const from = children.indexOf(id);
  const to = from + delta;
  const moving = children[from];
  const displaced = children[to];
  if (moving === undefined || displaced === undefined) {
    return normalized;
  }
  children[from] = displaced;
  children[to] = moving;
  return withChildren(normalized, parent, children);
}

/**
 * Put `ids` — siblings, in their current order — into a new group of `kind`, which takes the first
 * one's place. Returns `spec` unchanged when they do not share a parent.
 */
export function groupItems(spec: Spec, ids: readonly string[], kind: GroupKind): Spec {
  const normalized = normalize(spec);
  const firstId = ids[0];
  if (firstId === undefined) {
    return normalized;
  }
  const parent = parentOf(normalized, firstId);
  if (ids.some((id) => parentOf(normalized, id) !== parent)) {
    return normalized;
  }
  const siblings = childrenOf(normalized, parent);
  const members = siblings.filter((child) => ids.includes(child));
  const firstMember = members[0];
  if (firstMember === undefined || members.length !== ids.length) {
    return normalized;
  }
  const id = uniqueId(normalized, 'group');
  const first = siblings.indexOf(firstMember);
  const remaining = siblings.filter((child) => !members.includes(child));
  remaining.splice(first, 0, id);
  const withGroup: Spec = { ...normalized, groups: [...groups(normalized), { id, kind, name: '', members }] };
  return withChildren(withGroup, parent, remaining);
}

/** Dissolve `groupId`: its members take its place in its parent. */
export function ungroup(spec: Spec, groupId: string): Spec {
  const normalized = normalize(spec);
  const group = groups(normalized).find((candidate) => candidate.id === groupId);
  if (!group) {
    return normalized;
  }
  const parent = parentOf(normalized, groupId);
  const siblings = childrenOf(normalized, parent);
  const at = siblings.indexOf(groupId);
  const replaced = [...siblings.slice(0, at), ...group.members, ...siblings.slice(at + 1)];
  const without: Spec = { ...normalized, groups: groups(normalized).filter((candidate) => candidate.id !== groupId) };
  return withChildren(without, parent, replaced);
}

function renamed(spec: Spec, from: string, to: string): Spec {
  if (from === to) {
    return spec;
  }
  const rename = (id: string): string => (id === from ? to : id);
  return {
    ...spec,
    order: (spec.order ?? []).map(rename),
    groups: groups(spec).map((group) => ({ ...group, members: group.members.map(rename) })),
  };
}

/** Change the instrument `id`, keeping every reference to it when its id changes. */
export function updateInstrument(spec: Spec, id: string, patch: Partial<InstrumentSpec>): Spec {
  const normalized = normalize(spec);
  const next: Spec = {
    ...normalized,
    instruments: instruments(normalized).map((instrument) => (instrument.id === id ? { ...instrument, ...patch } : instrument)),
  };
  return patch.id === undefined ? next : renamed(next, id, patch.id);
}

/** Change the group `id`, keeping every reference to it when its id changes. */
export function updateGroup(spec: Spec, id: string, patch: Partial<Omit<GroupSpec, 'members'>>): Spec {
  const normalized = normalize(spec);
  const next: Spec = {
    ...normalized,
    groups: groups(normalized).map((group) => (group.id === id ? { ...group, ...patch } : group)),
  };
  return patch.id === undefined ? next : renamed(next, id, patch.id);
}
