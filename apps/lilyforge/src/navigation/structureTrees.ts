// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Projecting an LSP document outline and a `project/include-graph` answer into the shape the
 * `Tree` primitive renders.
 *
 * Pure and separate from the panel for the reason `quickOpen.ts` is: these carry real decisions —
 * which icon a symbol kind gets, how a cycle row reads, what a node's id has to encode for the
 * panel to navigate when it is activated — and a decision inside a `useMemo` is a decision nobody
 * can test.
 *
 * # Node ids carry the destination
 *
 * `Tree`'s `onAction` hands back a key, not a node, so every id here encodes where activating that
 * row goes: `outline:<line>:<character>` for the open document, and
 * `include:<line>:<character>:<walk path>|<file>` for the include tree, whose walk path is what
 * keeps two rows naming the same file distinct. {@link parseStructureId} is the other half;
 * nothing else parses these strings.
 */

import type * as lsp from 'vscode-languageserver-protocol';
import type { projectIncludeGraph } from '@lilyforge/lilybridge-client';

import type { IconName } from '../design-system/icons.js';
import type { TreeNode } from '../design-system/primitives/Tree.js';

/** Where activating a structure row goes. `null` for a row that is not a destination — an
 * unresolved include names no file, and a system include is outside the project. */
export type StructureTarget =
  | { kind: 'position'; line: number; character: number }
  | { kind: 'file'; path: string; line: number; character: number };

export function parseStructureId(id: string): StructureTarget | null {
  const outline = /^outline:(\d+):(\d+)$/u.exec(id);
  if (outline?.[1] !== undefined && outline[2] !== undefined) {
    return { kind: 'position', line: Number(outline[1]), character: Number(outline[2]) };
  }
  // `include:<line>:<character>:<walk path>|<file>`. The walk path — a `/`-joined chain of child
  // indices — is what makes two rows for the same file distinct keys, and it comes *before* the
  // `|` precisely so that everything after it is the file path, colons, spaces and all.
  const include = /^include:(\d+):(\d+):([^|]*)\|(.*)$/su.exec(id);
  if (include?.[1] !== undefined && include[2] !== undefined && include[4] !== undefined) {
    return { kind: 'file', path: include[4], line: Number(include[1]), character: Number(include[2]) };
  }
  return null;
}

/** The icon for one LSP symbol kind, over the set `lilyls::navigation::outline_entry` actually
 * produces. Anything else falls back to the generic block glyph rather than to no icon: a row with
 * no icon in a tree where every sibling has one reads as broken, not as neutral. */
function symbolIcon(kind: lsp.SymbolKind): IconName {
  switch (kind) {
    case 13: // Variable — an assignment.
      return 'variable';
    case 2: // Module — \book, \bookpart.
      return 'book';
    case 5: // Class — \score.
      return 'score';
    case 3: // Namespace — an explicit \new/\context.
      return 'list-tree';
    default:
      return 'block';
  }
}

/** Project an LSP document-symbol response into tree rows, preserving its own nesting. */
export function buildOutlineTree(symbols: readonly lsp.DocumentSymbol[]): TreeNode[] {
  return symbols.map((symbol) => ({
    id: `outline:${String(symbol.selectionRange.start.line)}:${String(symbol.selectionRange.start.character)}`,
    label: symbol.detail ? `${symbol.name} · ${symbol.detail}` : symbol.name,
    icon: symbolIcon(symbol.kind),
    children: symbol.children ? buildOutlineTree(symbol.children) : undefined,
  }));
}

/**
 * Project an include tree into tree rows.
 *
 * A node's *label* is the file, and its status is carried by the icon plus, for the two statuses
 * a reader would otherwise misread, a trailing word: an unresolved include and a cycle both look
 * exactly like an ordinary include otherwise, and the acceptance is that they are **visible**.
 *
 * `t` is passed in rather than imported so this stays a pure function — the same arrangement
 * `shell/workbench/registry.ts::workbenchPanelTitle` uses.
 */
export function buildIncludeTree(
  node: projectIncludeGraph.IncludeNodeDto,
  t: (key: string) => string,
  path = '',
): TreeNode {
  const line = node.site?.start.line ?? 0;
  const character = node.site?.start.character ?? 0;
  // The *including* file plus the site is where activating the row goes: the user is asking to see
  // the `\include` they are looking at, not the top of the file it names.
  const destination = node.from ?? node.path;
  const id = `include:${String(line)}:${String(character)}:${path}|${destination}`;
  return {
    id,
    label: labelFor(node, t),
    icon: includeIcon(node.status),
    children:
      node.includes.length > 0
        ? node.includes.map((child: projectIncludeGraph.IncludeNodeDto, index: number) =>
            buildIncludeTree(child, t, `${path}/${String(index)}`),
          )
        : undefined,
  };
}

function labelFor(
  node: projectIncludeGraph.IncludeNodeDto,
  t: (key: string) => string,
): string {
  switch (node.status) {
    case 'unresolved':
      return `${node.path} · ${t('navigation.include.unresolved')}`;
    case 'cycle':
      return `${node.path} · ${t('navigation.include.cycle')}`;
    case 'repeated':
      return `${node.path} · ${t('navigation.include.repeated')}`;
    case 'system':
      return `${node.path} · ${t('navigation.include.system')}`;
    case 'resolved':
    default:
      return node.path;
  }
}

function includeIcon(status: projectIncludeGraph.IncludeNodeStatusDto): IconName {
  switch (status) {
    case 'unresolved':
      return 'include-unresolved';
    case 'cycle':
      return 'include-cycle';
    case 'system':
      return 'file-text';
    case 'repeated':
    case 'resolved':
    default:
      return 'include';
  }
}

/**
 * The chain of symbols containing `position`, outermost first — what the breadcrumb bar's
 * semantic half shows.
 *
 * Here rather than in `Breadcrumbs.tsx` because the containment rule (the *innermost* match at each
 * level wins, and a range's end is inclusive of the caret sitting on it) is the whole behaviour of
 * that bar, and a decision inside a component is a decision nobody can test.
 */
export function containingChain(
  symbols: readonly lsp.DocumentSymbol[],
  position: { line: number; character: number },
): lsp.DocumentSymbol[] {
  const match = symbols.find((symbol) => contains(symbol.range, position));
  if (!match) {
    return [];
  }
  return [match, ...containingChain(match.children ?? [], position)];
}

function contains(range: lsp.Range, position: { line: number; character: number }): boolean {
  const afterStart =
    position.line > range.start.line ||
    (position.line === range.start.line && position.character >= range.start.character);
  const beforeEnd =
    position.line < range.end.line ||
    (position.line === range.end.line && position.character <= range.end.character);
  return afterStart && beforeEnd;
}
