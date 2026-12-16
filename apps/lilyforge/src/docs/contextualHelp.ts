// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The frontend endpoint for `lilyls`'s opaque `lilyforge-help:` targets.
 * The backend decides whether a token is a manual symbol, a manual search or a catalogue entry; this file
 * only routes that decision to the already-existing panel/store action.
 */

import { getCurrentBridgeClient } from '../bridge/currentClient.js';
import { openCatalogEntry } from '../catalog/openCatalogEntry.js';
import { focusWorkbenchPanel } from '../shell/workbench/actions.js';
import type { CatalogKind } from '../stores/catalogStore.js';
import { useDocsStore } from '../stores/docsStore.js';

export const CONTEXTUAL_HELP_COMMAND = 'lilyforge.openHelp';
export const CONTEXTUAL_HELP_SCHEME = 'lilyforge-help';

export type ContextualHelpTarget =
  | { kind: 'docs-symbol'; symbol: string }
  | { kind: 'docs-search'; query: string }
  | { kind: 'catalog'; 'catalog-kind': CatalogKind; name: string };

const CATALOG_KINDS = new Set<CatalogKind>(['grob', 'property', 'interface', 'context']);

/** Validate the open `Diagnostic.data`/command-argument slot before it reaches a store. */
export function parseContextualHelpTarget(value: unknown): ContextualHelpTarget | null {
  if (!value || typeof value !== 'object') {
    return null;
  }
  const record = value as Record<string, unknown>;
  if (record.kind === 'docs-symbol' && typeof record.symbol === 'string' && record.symbol !== '') {
    return { kind: 'docs-symbol', symbol: record.symbol };
  }
  if (record.kind === 'docs-search' && typeof record.query === 'string' && record.query.trim() !== '') {
    return { kind: 'docs-search', query: record.query };
  }
  if (
    record.kind === 'catalog'
    && typeof record['catalog-kind'] === 'string'
    && CATALOG_KINDS.has(record['catalog-kind'] as CatalogKind)
    && typeof record.name === 'string'
    && record.name !== ''
  ) {
    return {
      kind: 'catalog',
      'catalog-kind': record['catalog-kind'] as CatalogKind,
      name: record.name,
    };
  }
  return null;
}

/** Decode the URI form used in hover/completion Markdown and `Diagnostic.codeDescription`. */
export function contextualHelpTargetFromUri(uri: string): ContextualHelpTarget | null {
  let parsed: URL;
  try {
    parsed = new URL(uri);
  } catch {
    return null;
  }
  if (parsed.protocol !== `${CONTEXTUAL_HELP_SCHEME}:`) {
    return null;
  }
  if (parsed.search !== '' || parsed.hash !== '') {
    return null;
  }
  let segments: string[];
  try {
    segments = parsed.pathname.split('/').filter(Boolean).map((segment) => decodeURIComponent(segment));
  } catch {
    return null;
  }
  if (parsed.hostname === 'docs' && segments.length === 2 && segments[0] === 'symbol' && segments[1]) {
    return { kind: 'docs-symbol', symbol: segments[1] };
  }
  if (parsed.hostname === 'docs' && segments.length === 2 && segments[0] === 'search' && segments[1]?.trim()) {
    return { kind: 'docs-search', query: segments[1] };
  }
  if (
    parsed.hostname === 'catalog'
    && segments.length === 2
    && segments[0]
    && segments[1]
    && CATALOG_KINDS.has(segments[0] as CatalogKind)
  ) {
    return { kind: 'catalog', 'catalog-kind': segments[0] as CatalogKind, name: segments[1] };
  }
  return null;
}

/** Open a backend-decided target without reclassifying it in React. */
export function openContextualHelp(target: ContextualHelpTarget): void {
  if (target.kind === 'docs-search') {
    searchManualsFor(target.query);
    return;
  }
  if (target.kind === 'catalog') {
    openCatalogEntry(target['catalog-kind'], target.name);
    return;
  }

  focusWorkbenchPanel('documentation');
  const client = getCurrentBridgeClient();
  if (client) {
    void useDocsStore.getState().showSymbol(client, `\\${target.symbol.replace(/^\\/, '')}`);
  }
}

/**
 * The catalogue → manual half of the "links between manual pages and the catalogue's
 * entries": search the manuals for a catalogue entry's name.
 *
 * A search, not a resolved page. The manuals do not index grob or property names the way they index
 * commands, so there is no authored map to resolve through, and choosing one of the sections that
 * mention `NoteHead` would be a guess; the ranked list shows each with why it matched.
 */
export function searchManualsFor(name: string): void {
  focusWorkbenchPanel('documentation');
  useDocsStore.getState().setQuery({ text: name, manual: null });
}
