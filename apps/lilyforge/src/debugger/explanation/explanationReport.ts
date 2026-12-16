// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The debugger's report export: a shareable Markdown rendering of one
 * `ExplanationDto` — generated from the same typed model the panel renders, never a separate
 * hand-written summary. An unsupported/contradictory completeness renders as exactly that
 * ("unknown from the collected data"), never silently omitted.
 */

import type { traceExplainResult } from '@lilyforge/lilybridge-client';

function subjectText(subject: traceExplainResult.SubjectDto): string {
  switch (subject.kind) {
    case 'grob':
      return subject.grob['grob-type'];
    case 'pair':
      return `${subject.left['grob-type']} / ${subject.right['grob-type']}`;
    case 'build':
      return '(the build)';
    default:
      return String(subject satisfies never);
  }
}

function objectText(object: traceExplainResult.ClaimValueDto): string {
  switch (object.kind) {
    case 'tag':
      return object.value;
    case 'number':
      return String(object.value);
    case 'grob':
      return object.value['grob-type'];
    case 'text':
      return object.value;
    default:
      return String(object satisfies never);
  }
}

function completenessText(
  completeness: traceExplainResult.AnalysisCompletenessDto,
): string {
  switch (completeness.kind) {
    case 'complete':
      return 'complete';
    case 'partial':
      return `partial — unknown from the collected data (${completeness.gaps.map((gap) => gap.capability).join(', ')})`;
    case 'unsupported':
      return `unsupported: ${completeness.capability}`;
    case 'unavailable':
      return `unavailable: ${completeness.detail}`;
    default:
      return String(completeness satisfies never);
  }
}

/** Render `explanation` as a Markdown document, suitable for pasting into an issue or a lesson —
 * The instruction. */
export function renderExplanationReport(explanation: traceExplainResult.ExplanationDto): string {
  const lines: string[] = ['# Typographic debugger explanation', ''];

  lines.push(`**Completeness:** ${completenessText(explanation.completeness)}`, '');

  if (explanation.narrative) {
    lines.push('## Narrative', '', explanation.narrative, '');
  }

  lines.push('## Claims', '');
  if (explanation.claims.length === 0) {
    lines.push('_No claims._', '');
  } else {
    for (const claim of explanation.claims) {
      lines.push(
        `- **${claim['rule-id']}** — ${subjectText(claim.subject)} *${claim.predicate}* ${objectText(claim.object)} ` +
          `(${String(claim.evidence.length)} piece(s) of evidence)`,
      );
    }
    lines.push('');
  }

  lines.push('## Remedies', '');
  if (explanation.remedies.length === 0) {
    lines.push('_No remedies._', '');
  } else {
    for (const remedy of explanation.remedies) {
      const doc = remedy.documentation
        ? ` — [${remedy.documentation['lilypond-line']} docs](${remedy.documentation.url})`
        : '';
      lines.push(`- (${remedy.risk} risk) ${remedy.condition}${doc}`);
    }
    lines.push('');
  }

  if (explanation.documentation.length > 0) {
    lines.push('## Documentation', '');
    for (const link of explanation.documentation) {
      lines.push(`- [${link['lilypond-line']}](${link.url})`);
    }
    lines.push('');
  }

  return lines.join('\n');
}
