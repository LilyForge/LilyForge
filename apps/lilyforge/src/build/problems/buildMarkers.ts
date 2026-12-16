// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Feeds the latest build's diagnostics onto Monaco's marker API, under a distinct owner from
 * `lilyls`'s own (`editor/lsp/diagnostics.ts`'s `OWNER`) — Monaco's marker API is namespaced per
 * owner, so both coexist without one clobbering the other. This is what makes the "synchronised
 * with Monaco's markers" true for a *build's* diagnostics too, not only the live analysis ones
 * the editor already wired: without this, a build-only diagnostic (a `-d` option LilyPond
 * rejected, for instance) would show in the Problems panel but never in the editor gutter.
 */

import { useEffect } from 'react';
import * as monaco from 'monaco-editor/editor/editor.api';
import type { build } from '@lilyforge/lilybridge-client';
import { useBuildStore } from '../../stores/buildStore.js';

const OWNER = 'lilybuild';

function severity(value: build.DiagnosticDto['severity']): monaco.MarkerSeverity {
  switch (value) {
    case 'warning':
      return monaco.MarkerSeverity.Warning;
    case 'information':
      return monaco.MarkerSeverity.Info;
    case 'hint':
      return monaco.MarkerSeverity.Hint;
    default:
      return monaco.MarkerSeverity.Error;
  }
}

function toMarker(entry: build.DiagnosticDto): monaco.editor.IMarkerData {
  return {
    severity: severity(entry.severity),
    message: entry.message,
    code: entry.code,
    startLineNumber: entry.primary.range.start.line + 1,
    startColumn: entry.primary.range.start.character + 1,
    endLineNumber: entry.primary.range.end.line + 1,
    endColumn: entry.primary.range.end.character + 1,
  };
}

/** Mount once regardless of which bottom-panel tab is active (`shell/panels/BottomPanel.tsx`), so
 * editor markers stay in sync with the latest build even while the Output tab is showing. */
export function useSyncBuildDiagnosticsToMonaco(): void {
  const latest = useBuildStore((store) => store.history[0]);

  useEffect(() => {
    const byUri = new Map<string, build.DiagnosticDto[]>();
    for (const entry of latest?.outcome.diagnostics ?? []) {
      const list = byUri.get(entry.primary.uri) ?? [];
      list.push(entry);
      byUri.set(entry.primary.uri, list);
    }

    // Every currently open model must be updated, including one with nothing wrong in this build
    // (clearing a marker from a file that is now clean) — not only the ones named above.
    for (const model of monaco.editor.getModels()) {
      const uri = model.uri.toString();
      monaco.editor.setModelMarkers(model, OWNER, (byUri.get(uri) ?? []).map(toMarker));
    }
  }, [latest]);
}
