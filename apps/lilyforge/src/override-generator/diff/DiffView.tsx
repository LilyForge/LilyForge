// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The grob inspector/ADR-0004: renders `OverrideProposalDto.diff`
 * **verbatim**, line by line, colouring each line purely from its own leading `+`/`-`/`@@`
 * character — a presentational formatting choice ADR-0004 explicitly permits ("choosing... an
 * icon"), never a second diff computation. This component never reads `edits`, never recomputes a
 * diff from before/after text, and never feeds `diff` back into anything `applyProposal` uses —
 * `edits` alone is the single source of truth for what gets written (this type's own doc).
 */

import './DiffView.css';

export interface DiffViewProps {
  diff: string;
}

function lineClass(line: string): string {
  if (line.startsWith('+++') || line.startsWith('---')) {
    return 'lf-diff-view__line lf-diff-view__line--header';
  }
  if (line.startsWith('@@')) {
    return 'lf-diff-view__line lf-diff-view__line--hunk';
  }
  if (line.startsWith('+')) {
    return 'lf-diff-view__line lf-diff-view__line--added';
  }
  if (line.startsWith('-')) {
    return 'lf-diff-view__line lf-diff-view__line--removed';
  }
  return 'lf-diff-view__line';
}

export function DiffView({ diff }: DiffViewProps): React.JSX.Element {
  const lines = diff.split('\n');
  return (
    <pre className="lf-diff-view">
      {lines.map((line, index) => (
        <div key={index} className={lineClass(line)}>
          {line.length > 0 ? line : ' '}
        </div>
      ))}
    </pre>
  );
}
