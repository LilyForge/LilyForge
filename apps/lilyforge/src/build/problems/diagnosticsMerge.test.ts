// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { mergeProblems, groupProblems, fromBuildDiagnostics } from './diagnosticsMerge.js';
import type * as lsp from 'vscode-languageserver-protocol';
import type { build } from '@lilyforge/lilybridge-client';

function lspDiagnostic(overrides: Partial<lsp.Diagnostic> = {}): lsp.Diagnostic {
  return {
    range: { start: { line: 1, character: 0 }, end: { line: 1, character: 5 } },
    message: 'unterminated string',
    severity: 1,
    ...overrides,
  };
}

function buildDiagnostic(overrides: Partial<build.DiagnosticDto> = {}): build.DiagnosticDto {
  return {
    severity: 'error',
    code: 'LB0001',
    message: 'LilyPond rejected the command line',
    primary: { uri: 'file:///project/score.ly', range: { start: { line: 0, character: 0 }, end: { line: 0, character: 1 } } },
    related: [],
    source: 'LilyCore',
    fixes: [],
    tags: [],
    ...overrides,
  };
}

describe('mergeProblems', () => {
  it('combines both sources into one flat list', () => {
    const entries = mergeProblems(
      { 'file:///project/score.ly': [lspDiagnostic()] },
      [buildDiagnostic()],
    );
    expect(entries).toHaveLength(2);
    expect(entries.map((entry) => entry.origin).sort()).toEqual(['build', 'ls']);
  });

  it('an empty history entry (no build yet) produces no build-origin entries', () => {
    expect(fromBuildDiagnostics(undefined)).toEqual([]);
  });

  it('a build diagnostic keeps its inline fixes; an LSP diagnostic never fabricates any', () => {
    const fix = { title: 'Add missing version', edits: [], applicability: 'machine-applicable' as const };
    const entries = mergeProblems(
      { 'file:///project/score.ly': [lspDiagnostic()] },
      [buildDiagnostic({ fixes: [fix] })],
    );
    const buildEntry = entries.find((entry) => entry.origin === 'build');
    const lsEntry = entries.find((entry) => entry.origin === 'ls');
    expect(buildEntry?.fixes).toEqual([fix]);
    expect(lsEntry?.fixes).toEqual([]);
  });

  it('retains only a validated contextual-help target from LSP diagnostic data', () => {
    const [entry] = mergeProblems(
      {
        'file:///project/score.ly': [lspDiagnostic({
          data: { kind: 'catalog', 'catalog-kind': 'property', name: 'extra-offset' },
        })],
      },
      [],
    );
    expect(entry?.help).toEqual({
      kind: 'catalog',
      'catalog-kind': 'property',
      name: 'extra-offset',
    });
  });
});

describe('groupProblems', () => {
  const entries = mergeProblems(
    {
      'file:///a.ly': [lspDiagnostic({ severity: 1 })],
      'file:///b.ly': [lspDiagnostic({ severity: 2 })],
    },
    [],
  );

  it('groups by file, sorted for stable ordering', () => {
    const groups = groupProblems(entries, 'file');
    expect(groups.map((group) => group.label)).toEqual(['file:///a.ly', 'file:///b.ly']);
  });

  it('groups by severity, omitting severities with nothing in them', () => {
    const groups = groupProblems(entries, 'severity');
    expect(groups.map((group) => group.key)).toEqual(['error', 'warning']);
  });
});
