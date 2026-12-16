// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Merges `lilyls`'s live diagnostics (`useDiagnosticsStore`) and the most recent build's
 * (`useBuildStore().history[0]?.outcome.diagnostics`) into one flat list the Problems panel
 * renders ("one source of diagnostic truth, two
 * presentations"). Pure and DOM-free so it is trivially testable without Monaco or a store.
 */

import type * as lsp from 'vscode-languageserver-protocol';
import type { build, diagnostic } from '@lilyforge/lilybridge-client';
import { parseContextualHelpTarget, type ContextualHelpTarget } from '../../docs/contextualHelp.js';

export type ProblemSeverity = 'error' | 'warning' | 'information' | 'hint';

export interface ProblemEntry {
  key: string;
  uri: string;
  severity: ProblemSeverity;
  message: string;
  /** A human label for the "by source component" filter. */
  source: string;
  line: number;
  character: number;
  origin: 'ls' | 'build';
  /** Only ever populated for a build-sourced entry: `DiagnosticDto.fixes` already carries the
   * edits inline, with no second round trip the way an LSP code action needs
   * (`crates/lilybridge/src/dto/diagnostic.rs`'s own doc on `SuggestedFixDto`). */
  fixes: diagnostic.SuggestedFixDto[];
  /** Backend-decided offline manual/catalogue destination, when this diagnostic has one. */
  help: ContextualHelpTarget | null;
}

function lspSeverityLabel(value: lsp.DiagnosticSeverity | undefined): ProblemSeverity {
  switch (value) {
    case 2:
      return 'warning';
    case 3:
      return 'information';
    case 4:
      return 'hint';
    default:
      return 'error';
  }
}

function lspSourceLabel(diagnosticEntry: lsp.Diagnostic): string {
  return diagnosticEntry.source ?? 'lilyls';
}

export function fromLspDiagnostics(byUri: Record<string, lsp.Diagnostic[]>): ProblemEntry[] {
  const entries: ProblemEntry[] = [];
  for (const [uri, diagnostics] of Object.entries(byUri)) {
    diagnostics.forEach((entry, index) => {
      entries.push({
        key: `ls:${uri}:${String(index)}`,
        uri,
        severity: lspSeverityLabel(entry.severity),
        message: typeof entry.message === 'string' ? entry.message : entry.message.value,
        source: lspSourceLabel(entry),
        line: entry.range.start.line,
        character: entry.range.start.character,
        origin: 'ls',
        fixes: [],
        help: parseContextualHelpTarget(entry.data),
      });
    });
  }
  return entries;
}

function buildSourceLabel(source: diagnostic.DiagnosticSource): string {
  if (typeof source === 'string') {
    return source;
  }
  return `LilyBuild (${source.LilyBuild.lilypond_version})`;
}

export function fromBuildDiagnostics(diagnostics: build.DiagnosticDto[] | undefined): ProblemEntry[] {
  return (diagnostics ?? []).map((entry, index) => ({
    key: `build:${entry.primary.uri}:${String(index)}`,
    uri: entry.primary.uri,
    severity: entry.severity,
    message: entry.message,
    source: buildSourceLabel(entry.source),
    line: entry.primary.range.start.line,
    character: entry.primary.range.start.character,
    origin: 'build',
    fixes: entry.fixes,
    help: null,
  }));
}

export function mergeProblems(
  byUri: Record<string, lsp.Diagnostic[]>,
  buildDiagnostics: build.DiagnosticDto[] | undefined,
): ProblemEntry[] {
  return [...fromLspDiagnostics(byUri), ...fromBuildDiagnostics(buildDiagnostics)];
}

export interface ProblemGroup {
  key: string;
  label: string;
  entries: ProblemEntry[];
}

const SEVERITY_ORDER: ProblemSeverity[] = ['error', 'warning', 'information', 'hint'];

export function groupProblems(entries: ProblemEntry[], by: 'file' | 'severity'): ProblemGroup[] {
  if (by === 'severity') {
    return SEVERITY_ORDER.map((severity) => ({
      key: severity,
      label: severity,
      entries: entries.filter((entry) => entry.severity === severity),
    })).filter((group) => group.entries.length > 0);
  }
  const byFile = new Map<string, ProblemEntry[]>();
  for (const entry of entries) {
    const list = byFile.get(entry.uri) ?? [];
    list.push(entry);
    byFile.set(entry.uri, list);
  }
  return [...byFile.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([uri, groupEntries]) => ({ key: uri, label: uri, entries: groupEntries }));
}
