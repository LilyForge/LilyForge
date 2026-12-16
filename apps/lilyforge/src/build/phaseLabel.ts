// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The words for the step a build last announced, shared by every surface that shows a running
 * build.
 */

import type { buildProgress } from '@lilyforge/lilybridge-client';

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** A literal `t()` call per branch, so the extractor sees every key. */
export function phaseLabel(t: Translate, phase: buildProgress.BuildPhaseEntryDto['phase']): string {
  switch (phase.phase) {
    case 'starting':
      return t('build.phase.starting');
    // LilyPond announces that it is interpreting on a line it completes only when it has finished,
    // so the stretch that follows "parsing" covers both.
    case 'parsing':
      return t('build.phase.parsing');
    case 'interpreting':
      return t('build.phase.interpreting');
    case 'preprocessing':
      return t('build.phase.preprocessing');
    case 'page-layout':
      return t('build.phase.pageLayout');
    case 'drawing':
      return t('build.phase.drawing');
    case 'converting':
      return t('build.phase.converting', { format: phase.format });
    case 'finished':
      return t('build.phase.finished');
  }
}