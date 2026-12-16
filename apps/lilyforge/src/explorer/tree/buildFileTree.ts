// SPDX-License-Identifier: GPL-3.0-or-later

/** Builds the hierarchical `TreeNode[]` the design system's `Tree` primitive needs from
 * `FileTreeDto`'s flat file list — the DTO stays flat
 * (its own doc explains why: hierarchy is a presentation concern, so it belongs here, not in the
 * wire shape). Directories are synthesised from path segments; nothing about a directory's own
 * existence is asserted beyond "some file's path passes through here". */

import type { TreeNode } from '../../design-system/primitives/index.js';
import type { projectFileChanged } from '@lilyforge/lilybridge-client';
import { fileIconName } from './fileIcon.js';

type ProjectFileDto = projectFileChanged.ProjectFileDto;

interface MutableNode {
  id: string;
  label: string;
  isDirectory: boolean;
  children: Map<string, MutableNode>;
  file: ProjectFileDto | undefined;
}

export interface FileTree {
  nodes: readonly TreeNode[];
  /** Every file, by its tree node id (== its path) — `Tree` itself only knows ids and labels; a
   * caller reacting to selection/activation looks the real `ProjectFileDto` up here. */
  filesById: ReadonlyMap<string, ProjectFileDto>;
}

export function buildFileTree(
  files: readonly ProjectFileDto[],
  decorate: (file: ProjectFileDto) => React.ReactNode,
): FileTree {
  const root: MutableNode = { id: '', label: '', isDirectory: true, children: new Map(), file: undefined };
  const filesById = new Map<string, ProjectFileDto>();

  for (const file of files) {
    const segments = file.path.split('/').filter((segment) => segment.length > 0);
    let current = root;
    let currentPath = '';
    segments.forEach((segment, index) => {
      currentPath = currentPath ? `${currentPath}/${segment}` : segment;
      const isLeaf = index === segments.length - 1;
      let child = current.children.get(segment);
      if (!child) {
        child = {
          id: currentPath,
          label: segment,
          isDirectory: !isLeaf,
          children: new Map(),
          file: undefined,
        };
        current.children.set(segment, child);
      }
      if (isLeaf) {
        child.file = file;
        filesById.set(currentPath, file);
      }
      current = child;
    });
  }

  return { nodes: toTreeNodes(root, decorate), filesById };
}

function toTreeNodes(
  node: MutableNode,
  decorate: (file: ProjectFileDto) => React.ReactNode,
): TreeNode[] {
  const entries = [...node.children.values()].sort((a, b) => {
    if (a.isDirectory !== b.isDirectory) {
      return a.isDirectory ? -1 : 1;
    }
    return a.label.localeCompare(b.label);
  });
  return entries.map((entry) => ({
    id: entry.id,
    label: entry.label,
    // A directory takes `Tree`'s own folder pair by leaving both unset; a file gets the icon its
    // role and extension imply (`./fileIcon.ts`). A synthesised directory node has no
    // `ProjectFileDto` of its own — nothing about a directory is asserted here beyond "some file's
    // path passes through it", which is this module's existing contract.
    icon: entry.file ? fileIconName(entry.file) : undefined,
    children: entry.isDirectory ? toTreeNodes(entry, decorate) : undefined,
    decoration: entry.file ? decorate(entry.file) : undefined,
  }));
}
