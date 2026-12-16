// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import { DiffView } from './DiffView.js';

describe('DiffView', () => {
  it('renders the diff string verbatim, one line per row, colouring only by leading character', () => {
    const diff = [
      '--- a/score.ly',
      '+++ b/score.ly',
      '@@ -1,3 +1,3 @@',
      ' \\version "2.26.0"',
      '-{ c4 }',
      '+{ \\override NoteHead.color = #red c4 }',
    ].join('\n');

    const { container } = render(<DiffView diff={diff} />);
    const lines = container.querySelectorAll('.lf-diff-view__line');
    expect(lines).toHaveLength(6);

    expect(lines[0]).toHaveClass('lf-diff-view__line--header');
    expect(lines[1]).toHaveClass('lf-diff-view__line--header');
    expect(lines[2]).toHaveClass('lf-diff-view__line--hunk');
    expect(lines[3]).not.toHaveClass('lf-diff-view__line--added');
    expect(lines[3]).not.toHaveClass('lf-diff-view__line--removed');
    expect(lines[4]).toHaveClass('lf-diff-view__line--removed');
    expect(lines[5]).toHaveClass('lf-diff-view__line--added');

    // Verbatim: every line's own text is untouched, never reformatted or reparsed.
    expect(lines[5]).toHaveTextContent('+{ \\override NoteHead.color = #red c4 }');
  });
});
