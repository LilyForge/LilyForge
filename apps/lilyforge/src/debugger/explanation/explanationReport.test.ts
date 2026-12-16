// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import type { traceExplainResult } from '@lilyforge/lilybridge-client';
import { renderExplanationReport } from './explanationReport.js';

const grob = (type: string): traceExplainResult.GrobIdDto2 => ({
  'grob-type': type,
  'context-path': ['Voice=one'],
  moment: { main: { numer: 0, denom: 1 }, grace: { numer: 0, denom: 1 } },
  ordinal: 0,
});

describe('renderExplanationReport', () => {
  it('renders an empty explanation honestly, not as an error', () => {
    const explanation: traceExplainResult.ExplanationDto = {
      claims: [],
      remedies: [],
      completeness: { kind: 'complete' },
      documentation: [],
      narrative: '',
    };
    const report = renderExplanationReport(explanation);
    expect(report).toContain('_No claims._');
    expect(report).toContain('_No remedies._');
    expect(report).toContain('complete');
  });

  it('renders a partial completeness as unknown-from-the-collected-data, never omitted', () => {
    const explanation: traceExplainResult.ExplanationDto = {
      claims: [],
      remedies: [],
      completeness: { kind: 'partial', gaps: [{ capability: 'grob-extent', reason: 'x' }] },
      documentation: [],
      narrative: '',
    };
    const report = renderExplanationReport(explanation);
    expect(report).toContain('unknown from the collected data');
    expect(report).toContain('grob-extent');
  });

  it('renders every claim with its rule id, subject, predicate and evidence count', () => {
    const explanation: traceExplainResult.ExplanationDto = {
      claims: [
        {
          'rule-id': 'collision.penetration',
          subject: { kind: 'pair', left: grob('NoteHead'), right: grob('Stem') },
          predicate: 'collides-with',
          object: { kind: 'tag', value: 'medium' },
          evidence: [{ kind: 'trace', sequence: 1 }],
        },
      ],
      remedies: [
        {
          condition: 'penetration exceeds threshold',
          action: { kind: 'adjust-property', property: 'padding' },
          risk: 'low',
          documentation: { 'lilypond-line': '2.26', url: 'https://lilypond.org/doc/v2.26/x' },
        },
      ],
      completeness: { kind: 'complete' },
      documentation: [{ 'lilypond-line': '2.26', url: 'https://lilypond.org/doc/v2.26/x' }],
      narrative: 'The NoteHead collides with the Stem.',
    };
    const report = renderExplanationReport(explanation);
    expect(report).toContain('collision.penetration');
    expect(report).toContain('NoteHead / Stem');
    expect(report).toContain('collides-with');
    expect(report).toContain('1 piece(s) of evidence');
    expect(report).toContain('low risk');
    expect(report).toContain('https://lilypond.org/doc/v2.26/x');
    expect(report).toContain('The NoteHead collides with the Stem.');
  });
});
