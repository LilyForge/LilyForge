// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Which icon a Project Explorer row shows.
 *
 * Kept apart from `buildFileTree.ts` (which turns a flat DTO list into a hierarchy) because it is
 * a different question with a different answer for the same node: the tree builder decides
 * *structure*, this decides *appearance*, and the two change for unrelated reasons. Reads only
 * facts `ProjectFileDto` already carries — a file's `role`, and its extension — and never asks the
 * backend anything.
 */

import type { IconName } from '../../design-system/icons.js';
import type { projectFileChanged } from '@lilyforge/lilybridge-client';

type ProjectFileDto = projectFileChanged.ProjectFileDto;

/**
 * Role first, extension second. `role` is the classification the project model actually computed
 * (`score`/`included`/`output`/…), so it is a better answer than the filename whenever it
 * disagrees — a `.ly` under `out/` is an output, not a score, and showing it with a score icon
 * would contradict what the Build Manager says about the same file.
 */
export function fileIconName(file: ProjectFileDto): IconName {
  if (file.role === 'output') {
    return 'file-output';
  }
  if (file.role === 'score' || file.role === 'included') {
    return 'file-music';
  }
  const extension = file.path.slice(file.path.lastIndexOf('.') + 1).toLowerCase();
  switch (extension) {
    case 'ly':
    case 'ily':
      return 'file-music';
    case 'md':
    case 'txt':
      return 'file-text';
    case 'toml':
    case 'json':
      return 'file-code';
    default:
      return 'file';
  }
}
