// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The "most recent history entry with a `Manifest` artifact" pattern every grob/geometry/trace
 * panel picks its build from — first established by `PreviewPanel.tsx` for "most recent with an
 * SVG artifact", then `GrobInspectorPanel.tsx` for the identical shape applied to instrumented
 * builds. Extracted here once this module's own Collisions/
 * Spacing panels became the third independent copy of the same two lines.
 */

import type { buildQueue } from '@lilyforge/lilybridge-client';

function hasManifestArtifact(entry: buildQueue.BuildHistoryEntryDto): boolean {
  return entry.outcome.artifacts.some((artifact) => artifact.kind.kind === 'manifest');
}

/** The most recent build in `history` that produced a `Manifest` artifact, or `undefined` when
 * none has yet — never a build the user is not looking at; these panels offer no picker of their
 * own, matching `PreviewPanel.tsx`'s own precedent for the same reason. */
export function mostRecentInstrumentedBuild(
  history: readonly buildQueue.BuildHistoryEntryDto[],
): buildQueue.BuildHistoryEntryDto | undefined {
  return history.find(hasManifestArtifact);
}
