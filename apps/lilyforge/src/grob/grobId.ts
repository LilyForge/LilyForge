// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * A [`GrobIdDto`] has no single scalar identity on the wire — it is five fields
 * (`crates/lilybridge/src/dto/grob.rs::GrobIdDto`). Everywhere this app needs a stable string key
 * (a `Map`/`Set` entry, a React list key) or a short human-readable label, it goes through the two
 * functions here rather than re-deriving either ad hoc at each call site.
 */

import type { grobInspect } from '@lilyforge/lilybridge-client';

type GrobIdDto = grobInspect.GrobIdDto;

/** A stable, order-independent key for `id` — `JSON.stringify` over the fields in a fixed order
 * (never the DTO's own possibly-varying property order), safe as a `Map`/`Set` key or a React
 * `key` prop. Never sent back over the wire; `id` itself is, unmodified. */
export function grobIdKey(id: GrobIdDto): string {
  return JSON.stringify([
    id['grob-type'],
    id['context-path'],
    id.moment.main.numer,
    id.moment.main.denom,
    id.moment.grace.numer,
    id.moment.grace.denom,
    id.ordinal,
    id.piece ?? null,
  ]);
}

/** A short label for display — never sent back over the wire, and never parsed back into a
 * `GrobIdDto` (the mistake `apps/lilyforge-cli`'s own `TYPE|CONTEXT|MOMENT|ORDINAL|PIECE` handle
 * exists for a shell, not a UI, per that module's own doc). */
export function grobIdLabel(id: GrobIdDto): string {
  const context = id['context-path'].join('/') || '(unattached)';
  const piece = id.piece === undefined || id.piece === null ? '' : ` #${String(id.piece)}`;
  return `${id['grob-type']} · ${context} [${String(id.ordinal)}]${piece}`;
}

/** `id`'s moment for display — a whole-note fraction (`3/4`), with the grace offset after it when
 * there is one. Formatting only: the fraction is shown exactly as the probe recorded it. */
export function grobMomentLabel(id: GrobIdDto): string {
  const fraction = ({ numer, denom }: { numer: number; denom: number }): string =>
    numer === 0 ? '0' : denom === 1 ? String(numer) : `${String(numer)}/${String(denom)}`;
  const main = fraction(id.moment.main);
  return id.moment.grace.numer === 0 ? main : `${main} (${fraction(id.moment.grace)})`;
}
