// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Rendering `SchemeValueDto`/`SchemeLeafDto` per their
 * actual variant, bounded and non-recursive for `Opaque`/cyclic values, matching `grobtrace`'s own
 * printer-bounding requirement — the console never collapses an unrepresentable value to a string
 * that looks like a real one. `List`/`ImproperList` show their elements one level deep as
 * `SchemeLeafDto`s (never a second recursive `SchemeValueDto` layer — see that type's own doc in
 * `crates/lilybridge/src/dto/trace.rs` for why); a nested list/improper-list leaf already carries
 * its own bounded `display` text from the backend, shown verbatim rather than re-parsed.
 *
 * Two functions, not one polymorphic one: `SchemeValueDto` and `SchemeLeafDto` share every
 * variant name but not every variant's *shape* (`list`/`improper-list` differ — the top-level type
 * carries real nested `SchemeLeafDto`s, the leaf type carries only pre-rendered text), so a single
 * function over their union loses TypeScript's own discriminated-union narrowing on exactly the
 * two variants that matter most here.
 */

import type { traceEvalResult } from '@lilyforge/lilybridge-client';

/** A single-line display string for one leaf-level value (never itself `list`/`improper-list`
 * nested further — see this module's own doc). Presentation-only formatting of an
 * already-classified value, never a decision about what the value means
 * (`docs/ADR/0004-logic-in-rust.md`). */
export function schemeLeafDisplay(value: traceEvalResult.SchemeLeafDto): string {
  switch (value.kind) {
    case 'bool':
      return value.value ? '#t' : '#f';
    case 'integer':
    case 'rational':
    case 'symbol':
      return value.value;
    case 'float':
      return String(value.value);
    case 'string':
      return JSON.stringify(value.value);
    case 'list':
      return value.display;
    case 'improper-list':
      return value.display;
    case 'grob':
      return value.display;
    case 'context':
      return value.names.join(' < ') || '(bare context)';
    case 'opaque':
      return `#<${value.type_name}: ${value.display}>`;
    case 'truncated':
      return '…(truncated)';
    default:
      return String(value satisfies never);
  }
}

/** A single-line display string for a top-level `SchemeValueDto`. */
export function schemeValueDisplay(value: traceEvalResult.SchemeValueDto): string {
  switch (value.kind) {
    case 'bool':
      return value.value ? '#t' : '#f';
    case 'integer':
    case 'rational':
    case 'symbol':
      return value.value;
    case 'float':
      return String(value.value);
    case 'string':
      return JSON.stringify(value.value);
    case 'list':
      return `(${value.values.map(schemeLeafDisplay).join(' ')})`;
    case 'improper-list':
      return `(${value.values.map(schemeLeafDisplay).join(' ')} . ${schemeLeafDisplay(value.tail)})`;
    case 'grob':
      return value.display;
    case 'context':
      return value.names.join(' < ') || '(bare context)';
    case 'opaque':
      return `#<${value.type_name}: ${value.display}>`;
    case 'truncated':
      return '…(truncated)';
    default:
      return String(value satisfies never);
  }
}
