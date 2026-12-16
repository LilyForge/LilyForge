// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What one Artifact Manager row can do, and the presentation decisions behind it.
 *
 * # Why a module rather than a component's body
 *
 * Two of these are real decisions with edge cases, and both are the kind that go quietly wrong:
 * which actions an artifact *kind* supports (previewing a `.log` is meaningless; comparing two
 * artifacts of different targets is not a comparison), and which of those this **build** was
 * granted the capability for (an action whose grant is refused is dropped, never
 * shown and silently inert). Keeping them here makes both testable and keeps them in one place
 * rather than one per call site.
 *
 * # The frontend never names a path
 *
 * Every action takes the artifact's opaque handle. Copy-path is the one that needs a real string,
 * and it gets it from `platform/resolve` — the backend resolving its own handle — rather than from
 * a path the row was carrying all along.
 */

import type { platformResolvedPath, platformTarget } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import type { MenuAction } from '../design-system/primitives/index.js';
import type { PlatformTarget } from '../stores/platformStore.js';
import type { ArtifactRecord } from '../stores/artifactStore.js';

/** The handle, in the shape every native action takes. */
export function artifactTarget(record: ArtifactRecord): PlatformTarget {
  return { kind: 'artifact', id: record.id };
}

/**
 * Whether this artifact is something the Preview panel can show.
 *
 * Only the rendered score formats. A `.log`, a `.midi` or the build manifest are real artifacts
 * worth listing, revealing and exporting — they are simply not *pages*, and offering "Preview" for
 * one would be an action that opens an empty pane.
 */
export function isPreviewable(record: ArtifactRecord): boolean {
  const format = record.format.toLowerCase();
  return (format === 'svg' || format === 'pdf' || format === 'png') && record.state === 'current';
}

/**
 * Whether two rows can be compared through the geometry diff engine.
 *
 * The engine compares two **builds** of comparable geometry, so: two different builds (comparing a
 * build with itself is a no-op), of the same target (two targets are two scores, and their
 * differences are not a regression), both rendered. `grobtrace::diff` refuses a staff-size mismatch
 * on its own; this only avoids offering a comparison that is obviously not one.
 */
export function canCompare(a: ArtifactRecord, b: ArtifactRecord): boolean {
  return (
    a['build-id'] !== b['build-id'] &&
    a['target-id'] === b['target-id'] &&
    isPreviewable(a) &&
    isPreviewable(b)
  );
}

/** The absolute path of `record`, resolved by the backend from its own handle. `null` when the
 * file is no longer there — a cleaned artifact resolves to a path that does not exist, and saying
 * so is better than copying a string that names nothing. */
export async function resolveArtifactPath(
  client: BridgeClient,
  record: ArtifactRecord,
): Promise<string | null> {
  const resolved = await client.request<
    { target: platformTarget.PlatformTargetParamsDto['target'] },
    platformResolvedPath.ResolvedPathDto
  >('platform/resolve', { target: artifactTarget(record) });
  return resolved.exists ? resolved.path : null;
}

/** What a row's action menu offers. Every handler is optional at the call site: an absent one is
 * an action this build cannot perform or this artifact kind does not support, and it is omitted
 * from the menu rather than rendered disabled. */
export interface ArtifactActionHandlers {
  onPreview?: () => void;
  /** Play a MIDI artifact in the proofreading transport. */
  onPlay?: () => void;
  onOpenExternally?: () => void;
  onReveal?: () => void;
  onPrint?: () => void;
  onCopyPath: () => void;
  onExport?: () => void;
  onCompare?: () => void;
  /** Show the log of the build that produced this artifact — the "originating diagnostics and
   * build log link". Absent when that build is no longer in the session's history, which is the
   * one case where the link could only open a different build's log. */
  onShowLog?: () => void;
}

/**
 * The row's actions, in menu order.
 *
 * `t` is passed rather than hooked so this can be called from a `useMemo` in a table builder as
 * well as from a component — `explorer/operations/RowActions.tsx`'s own arrangement, for its
 * reason.
 */
export function artifactActions(
  t: (key: string) => string,
  handlers: ArtifactActionHandlers,
): MenuAction[] {
  const actions: MenuAction[] = [];
  if (handlers.onPreview) {
    actions.push({ id: 'preview', label: t('artifacts.preview'), onAction: handlers.onPreview });
  }
  if (handlers.onPlay) {
    actions.push({ id: 'play', label: t('artifacts.play'), onAction: handlers.onPlay });
  }
  if (handlers.onOpenExternally) {
    actions.push({ id: 'open', label: t('artifacts.openExternally'), onAction: handlers.onOpenExternally });
  }
  if (handlers.onReveal) {
    actions.push({ id: 'reveal', label: t('artifacts.reveal'), onAction: handlers.onReveal });
  }
  if (handlers.onPrint) {
    actions.push({ id: 'print', label: t('artifacts.print'), onAction: handlers.onPrint });
  }
  actions.push({ id: 'copyPath', label: t('artifacts.copyPath'), onAction: handlers.onCopyPath });
  if (handlers.onExport) {
    actions.push({ id: 'export', label: t('artifacts.export'), onAction: handlers.onExport });
  }
  if (handlers.onCompare) {
    actions.push({ id: 'compare', label: t('artifacts.compare'), onAction: handlers.onCompare });
  }
  if (handlers.onShowLog) {
    actions.push({ id: 'showLog', label: t('artifacts.showLog'), onAction: handlers.onShowLog });
  }
  return actions;
}

/** `1.4 MB`. Bytes as the build recorded them, in the unit a reader can judge — a size column of
 * seven-digit byte counts is a column nobody reads. */
export function formatSize(bytes: number): string {
  if (bytes < 1024) {
    return `${String(bytes)} B`;
  }
  const units = ['KB', 'MB', 'GB'];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value.toFixed(value < 10 ? 1 : 0)} ${units[unit] ?? 'GB'}`;
}

/** A page artifact reads as `Page 3`; every other kind reads as its own word. */
export function kindLabel(t: (key: string) => string, record: ArtifactRecord): string {
  const kind = record.kind;
  switch (kind.kind) {
    case 'page':
      return `${t('artifacts.kind.page')} ${String(kind.number)}`;
    case 'score':
      return t('artifacts.kind.score');
    case 'cropped':
      return t('artifacts.kind.cropped');
    case 'preview':
      return t('artifacts.kind.preview');
    case 'log':
      return t('artifacts.kind.log');
    case 'midi':
      return t('artifacts.kind.midi');
    case 'manifest':
      return t('artifacts.kind.manifest');
    case 'trace':
      return t('artifacts.kind.trace');
    case 'performance':
      return t('artifacts.kind.performance');
    case 'other':
    default:
      return t('artifacts.kind.other');
  }
}
