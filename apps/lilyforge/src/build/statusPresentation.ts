// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Shared status vocabulary for the Build Manager and Output panel — one place deciding "is this a
 * failure" so `docs/BUILDS.md`'s own exit-code distinction (a build that only warns is not a
 * failure, AC-2) is applied identically everywhere a `BuildStatusDto` is shown, not re-derived per
 * component.
 */

import type { build } from '@lilyforge/lilybridge-client';

export type StatusTone = 'success' | 'warning' | 'error' | 'neutral';

export function statusTone(status: build.BuildStatusDto): StatusTone {
  switch (status.status) {
    case 'succeeded':
      return 'success';
    case 'succeeded-with-warnings':
      return 'warning';
    case 'failed':
    case 'timed-out':
      return 'error';
    case 'cancelled':
    case 'not-run':
      return 'neutral';
    default:
      return 'neutral';
  }
}

/** A `t` function narrow enough to call with a bare key — `useTranslation()`'s own `t` inside a
 * component, or `i18next.t` directly outside one (`stores/buildStore.ts`'s own notification push,
 * which has no hook context). */
type Translate = (key: string) => string;

/** The status label, via a literal `t()` call per branch — not a template-literal key
 * (`` `build.status.${status.status}` ``), because `i18next-cli`'s static extractor cannot see a
 * dynamically constructed key and would prune every `build.status.*` entry as unused the next
 * time someone runs `npm run i18n:extract`. */
export function statusLabel(t: Translate, status: build.BuildStatusDto): string {
  switch (status.status) {
    case 'succeeded':
      return t('build.status.succeeded');
    case 'succeeded-with-warnings':
      return t('build.status.succeeded-with-warnings');
    case 'failed':
      return t('build.status.failed');
    case 'timed-out':
      return t('build.status.timed-out');
    case 'cancelled':
      return t('build.status.cancelled');
    case 'not-run':
      return t('build.status.not-run');
  }
}
