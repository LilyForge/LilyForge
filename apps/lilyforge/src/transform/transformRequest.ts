// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Turning the parameter dialog's fields into a `transform/plan` request.
 *
 * Only the *shape* of each value is checked here — a count is a whole number, an interval looks
 * like `M3` — so the dialog can say what is missing while the user types. Whether `es'` is a
 * pitch in the document's language, or `3/2` a tuplet LilyPond writes, is the Rust planner's
 * answer, which comes back as a refusal naming the parameter. No transformation logic lives here
 * (ADR-0004); this module never builds LilyPond text.
 */

import type { transformCatalogResult, transformPlan } from '@lilyforge/lilybridge-client';

export type OperationInfo = transformCatalogResult.TransformOperationInfoDto;
export type OperationRequest = transformPlan.TransformOperationDto;
export type OperationId = OperationRequest['operation'];
export type FieldValues = Record<string, string | boolean>;

/** Every operation the bridge defines, in the catalogue's order. `satisfies` makes a new operation
 * in the generated type a compile error here until it is listed. */
export const OPERATION_IDS = [
  'transpose',
  'transpose-interval',
  'to-absolute',
  'to-relative',
  'change-language',
  'respell',
  'scale-durations',
  'make-durations-explicit',
  'remove-redundant-durations',
  'wrap-tuplet',
  'unwrap-tuplet',
  'join-tied-notes',
  'split-dotted-notes',
  'extract-variable',
  'inline-variable',
  'move-definition',
  'wrap',
] as const satisfies readonly OperationId[];

type Missing = Exclude<OperationId, (typeof OPERATION_IDS)[number]>;
// A compile-time proof the list is complete: `Missing` must be `never`.
const COMPLETE: Missing extends never ? true : false = true;
void COMPLETE;

export type Scaffold = 'relative' | 'transpose' | 'repeat' | 'tag' | 'voice' | 'context';

/** Which of `wrap`'s parameters each scaffold reads. */
export const WRAP_FIELDS: Record<Scaffold, { required: string[]; optional: string[] }> = {
  relative: { required: [], optional: ['reference'] },
  transpose: { required: ['from', 'to'], optional: [] },
  repeat: { required: ['kind', 'count'], optional: [] },
  tag: { required: ['name'], optional: [] },
  voice: { required: [], optional: ['name'] },
  context: { required: ['context'], optional: ['name'] },
};

/** The parameters a dialog shows for `info` given the current values: for `wrap`, only the chosen
 * scaffold's. */
export function visibleParameters(info: OperationInfo, values: FieldValues): transformCatalogResult.TransformParameterDto[] {
  if (info.id !== 'wrap') {
    return info.parameters;
  }
  const scaffold = (values.scaffold as Scaffold | undefined) ?? 'relative';
  const fields = WRAP_FIELDS[scaffold];
  return info.parameters
    .filter((parameter) => parameter.name === 'scaffold' || fields.required.includes(parameter.name) || fields.optional.includes(parameter.name))
    .map((parameter) => (parameter.name === 'scaffold' ? parameter : { ...parameter, required: fields.required.includes(parameter.name) }));
}

const SHAPES: Partial<Record<string, RegExp>> = {
  pitch: /^[A-Za-z][A-Za-z-]*[',]*$/,
  interval: /^[+-]?[PMmAd]\d{1,2}$/,
  ratio: /^\d{1,2}(\/\d{1,2})?$/,
  name: /^[A-Za-z]+$/,
  path: /^[^"\\\n]+\.(ly|ily|lyi)$/i,
  count: /^\d{1,2}$/,
};

/** The problem with each field, as an i18n key, and the request when there is none. */
export function buildOperation(info: OperationInfo, values: FieldValues): { operation: OperationRequest | null; problems: Record<string, string> } {
  const problems: Record<string, string> = {};
  const fields: Record<string, string | number | boolean> = {};
  const scaffold: Record<string, string | number | boolean> = {};
  for (const parameter of visibleParameters(info, values)) {
    const raw = values[parameter.name];
    if (parameter.kind === 'flag') {
      fields[parameter.name] = raw === true;
      continue;
    }
    const text = typeof raw === 'string' ? raw.trim() : '';
    if (text.length === 0) {
      if (parameter.required) {
        problems[parameter.name] = 'transform.problem.required';
      }
      continue;
    }
    const shape = SHAPES[parameter.kind];
    if (shape && !shape.test(text)) {
      problems[parameter.name] = `transform.problem.${parameter.kind}`;
      continue;
    }
    if (parameter.kind === 'choice' && !parameter.choices.includes(text)) {
      problems[parameter.name] = 'transform.problem.choice';
      continue;
    }
    const value = parameter.kind === 'count' ? Number(text) : text;
    if (info.id === 'wrap' && parameter.name !== 'scaffold') {
      scaffold[parameter.name] = value;
    } else {
      fields[parameter.name] = value;
    }
  }
  if (Object.keys(problems).length > 0) {
    return { operation: null, problems };
  }
  if (info.id === 'wrap') {
    const kind = (values.scaffold as Scaffold | undefined) ?? 'relative';
    return { operation: { operation: 'wrap', scaffold: { scaffold: kind, ...scaffold } } as OperationRequest, problems };
  }
  return { operation: { operation: info.id, ...fields } as OperationRequest, problems };
}

/** FNV-1a over UTF-8 bytes, as 16 hex digits — `lilyparse::transform::revision`, so the editor can
 * tell whether a model still holds the text a plan was made from. */
export function revision(text: string): string {
  // Two 32-bit halves rather than a `BigInt`, which the build target does not transform. The
  // prime is 2^40 + 0x1b3, so multiplying is `h * 0x1b3` plus `h << 40`, whose only part below
  // 2^64 is the low half shifted into the high half.
  let high = 0xcbf29ce4;
  let low = 0x84222325;
  for (const byte of new TextEncoder().encode(text)) {
    low = (low ^ byte) >>> 0;
    const product = low * 0x1b3;
    const carry = Math.floor(product / 0x100000000);
    high = (Math.imul(high, 0x1b3) + carry + Math.imul(low, 0x100)) >>> 0;
    low = product >>> 0;
  }
  return high.toString(16).padStart(8, '0') + low.toString(16).padStart(8, '0');
}
