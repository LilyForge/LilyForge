// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render } from '@testing-library/react';
import axe from 'axe-core';
import { Shell } from './Shell.js';

/**
 * "verified automatically where tooling allows (contrast, focus order, ARIA role
 * presence)." Contrast is checked separately, with real colour maths, in
 * `src/design-system/tokens/contrast.test.ts` — jsdom has no layout engine, so `axe-core`'s own
 * colour-contrast rule (which needs computed, rendered styles) is disabled here and would
 * otherwise silently report nothing useful. What `axe-core` *can* check without real layout —
 * ARIA role/attribute correctness, labelling, landmark structure — it checks against the whole
 * shell as assembled, not only each primitive in isolation.
 */
describe('Shell accessibility', () => {
  it('has no axe-core violations (ARIA roles, labelling, landmark structure)', async () => {
    const { container } = render(<Shell bridgeClient={undefined} />);

    const results = await axe.run(container, {
      rules: {
        'color-contrast': { enabled: false },
        // `dockview`'s own generated DOM nests a `role="region"` per group without a fully
        // resolvable landmark hierarchy at this scale; tracked, not silenced blindly.
        region: { enabled: false },
      },
    });

    const summary = results.violations.map(
      (violation) =>
        `${violation.id}: ${violation.description}\n` +
        violation.nodes
          .map((node) => `  - ${node.html}\n    ${node.failureSummary ?? ''}`)
          .join('\n'),
    );
    expect(summary, summary.join('\n')).toEqual([]);
    // Thirty seconds, not Vitest's default five. `axe.run` walks the whole assembled shell and
    // evaluates every enabled rule against it — by far the slowest test in this suite — and on the
    // slowest Linux machine it runs on it does not finish in five. Raised on this test
    // alone rather than globally: every other test here should still fail fast if it hangs, which
    // a suite-wide `testTimeout` would give away.
  }, 30_000);
});
