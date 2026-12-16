// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Turns one `ProjectMetadataDto`/`ContextTreeDto` into
 * the `Tree` primitive's own `TreeNode[]` shape — presentation only, no field here is ever
 * re-interpreted (a `\header` field's `value` is shown exactly as `crates/lilybridge/src/dto/metadata.rs`
 * projected it, unparsed). Node labels use LilyPond's own block/directive syntax (`\book`,
 * `\header`, …) rather than translated prose, matching `CollisionsPanel.tsx`'s own precedent for
 * a DTO's literal vocabulary needing no i18n key of its own.
 */

import type { projectMetadataResult } from '@lilyforge/lilybridge-client';
import type { TreeNode } from '../design-system/primitives/index.js';

function fieldNodes(
  idPrefix: string,
  blockLabel: string,
  fields: readonly projectMetadataResult.HeaderFieldDto[],
): TreeNode | null {
  if (fields.length === 0) {
    return null;
  }
  return {
    id: `${idPrefix}-${blockLabel}`,
    label: blockLabel,
    children: fields.map((field, index) => ({
      id: `${idPrefix}-${blockLabel}-${String(index)}`,
      label: `${field.name} = ${field.value}`,
    })),
  };
}

function scoreNode(
  idPrefix: string,
  score: projectMetadataResult.ScoreMetadataDto,
  index: number,
): TreeNode {
  const id = `${idPrefix}-score-${String(index)}`;
  const children = [
    fieldNodes(id, '\\header', score.header),
    fieldNodes(id, '\\paper', score.paper),
    fieldNodes(id, '\\layout', score.layout),
  ].filter((node): node is TreeNode => node !== null);
  return { id, label: '\\score', children };
}

function bookPartNode(
  idPrefix: string,
  part: projectMetadataResult.BookPartMetadataDto,
  index: number,
): TreeNode {
  const id = `${idPrefix}-bookpart-${String(index)}`;
  const children = [
    fieldNodes(id, '\\header', part.header),
    fieldNodes(id, '\\paper', part.paper),
    fieldNodes(id, '\\layout', part.layout),
    ...part.scores.map((score, scoreIndex) => scoreNode(id, score, scoreIndex)),
  ].filter((node): node is TreeNode => node !== null);
  return { id, label: '\\bookpart', children };
}

function bookNode(book: projectMetadataResult.BookMetadataDto, index: number): TreeNode {
  const id = `book-${String(index)}`;
  const children = [
    fieldNodes(id, '\\header', book.header),
    fieldNodes(id, '\\paper', book.paper),
    fieldNodes(id, '\\layout', book.layout),
    ...book['book-parts'].map((part, partIndex) => bookPartNode(id, part, partIndex)),
    ...book.scores.map((score, scoreIndex) => scoreNode(id, score, scoreIndex)),
  ].filter((node): node is TreeNode => node !== null);
  return { id, label: '\\book', children };
}

/** The file/book/bookpart/score structure, as a tree — file-level fields and top-level scores are
 * siblings of every `\book`, matching how they actually sit in the source (not nested under a
 * synthetic "file" root the DTO itself has no concept of). */
export function buildStructureTree(
  metadata: projectMetadataResult.ProjectMetadataDto,
): TreeNode[] {
  const nodes: TreeNode[] = [];
  const fileFields = fieldNodes('file', '\\header / top-level fields', metadata['file-assignments']);
  if (fileFields) {
    nodes.push(fileFields);
  }
  metadata.books.forEach((book, index) => {
    nodes.push(bookNode(book, index));
  });
  metadata['top-level-scores'].forEach((score, index) => {
    nodes.push(scoreNode('top-level', score, index));
  });
  return nodes;
}

function nestingLabel(nesting: projectMetadataResult.ContextNodeDto['nesting']): string {
  switch (nesting.kind) {
    case 'no-parent-to-check':
      return 'no parent to check';
    case 'accepted':
      return 'accepted';
    case 'unexpected':
      return 'unexpected';
    case 'unknown-context-type':
      return `unknown context type: ${nesting.context_type}`;
    case 'parent-type-unknown':
      return `parent's context type unknown: ${nesting.context_type}`;
    default:
      return String(nesting satisfies never);
  }
}

/** The statically inferred context hierarchy, rebuilt from `ContextTreeDto.nodes`'s own flat,
 * parent-indexed list (`docs/GLOSSARY.md`'s "static approximation", never claimed authoritative;
 * every node's `nesting` is shown, not collapsed to a pass/fail). A node whose declared `parent`
 * index does not resolve (out of range — should not happen against a real `ContextTree`, but this
 * is presentation code, not a re-verification of the backend's own invariant) is treated as a root
 * rather than dropped, so nothing a real build produced silently disappears from the tree. */
export function buildContextTree(nodes: readonly projectMetadataResult.ContextNodeDto[]): TreeNode[] {
  const childrenOf = new Map<number, number[]>();
  const roots: number[] = [];
  nodes.forEach((node, index) => {
    if (node.parent !== null && node.parent !== undefined && node.parent < nodes.length) {
      const siblings = childrenOf.get(node.parent) ?? [];
      siblings.push(index);
      childrenOf.set(node.parent, siblings);
    } else {
      roots.push(index);
    }
  });

  function toTreeNode(index: number): TreeNode {
    const node = nodes[index];
    if (!node) {
      return { id: `context-${String(index)}`, label: '(missing node)' };
    }
    const name = node.name ? ` = "${node.name}"` : '';
    const type = node['context-type'] ?? '(unrecognised)';
    const position = `${String(node.location.range.start.line + 1)}:${String(
      node.location.range.start.character + 1,
    )}`;
    const children = childrenOf.get(index)?.map(toTreeNode);
    return {
      id: `context-${String(index)}`,
      label: `${type}${name} · ${position} · ${nestingLabel(node.nesting)}`,
      children,
    };
  }

  return roots.map(toTreeNode);
}
