// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The authoring tools' budget for applying a transformation: one atomic edit, under 100 ms in the
 * frontend. Measured on a real Monaco model — the cost is the model's, so a fake would measure
 * nothing — with the plan the Rust budget test plans (`lilyparse::transform::tests::
 * a_plan_over_a_long_part_is_inside_the_prompts_budget`): a 1,200-bar, 4,800-note part, every note
 * rewritten by a transposition.
 */

import * as monaco from 'monaco-editor';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { applyPlan, type Plan } from './applyPlan.js';
import { revision } from './transformRequest.js';

const PATH = 'violin.ily';
const BARS = 1_200;
const BAR = "c'4 d'4 e'4 f'4 |";
const PREFIX = 'violin = \\relative {\n';

function part(bar: string): string {
  return `${PREFIX}${Array.from({ length: BARS }, () => `  ${bar}\n`).join('')}}\n`;
}

/** Every note of every bar rewritten, one edit per note, as `transpose` plans it. */
function transposition(before: string): Plan {
  const edits = [];
  for (let bar = 0; bar < BARS; bar += 1) {
    const line = bar + 1;
    for (let note = 0; note < 4; note += 1) {
      const character = 2 + note * 4;
      edits.push({
        range: { start: { line, character }, end: { line, character: character + 2 } },
        text: ["d'", "e'", "fis'", "g'"][note] ?? '',
      });
    }
  }
  return {
    operation: 'transpose',
    title: 'Transpose',
    summary: [],
    assumptions: [],
    diff: '',
    verification: { state: 'verified', events: BARS * 4, reason: null, mismatches: [] },
    applicable: true,
    changes: [{
      path: PATH,
      created: false,
      'base-revision': revision(before),
      edits,
      'new-text': part("d'4 e'4 fis'4 g'4 |"),
    }],
    'unit-revisions': [{ path: PATH, revision: revision(before) }],
  };
}

describe('applying a transformation plan', () => {
  beforeEach(() => {
    useTabsStore.getState().closeAll();
    for (const model of monaco.editor.getModels()) {
      model.dispose();
    }
  });

  /**
   * The best of five applies, each followed by an undo. The cost is the code's; what a run shares a
   * machine with is not — Vitest runs files in parallel workers, and a shared Linux runner is
   * several times slower under that load — and the fastest run is the one that contention inflates
   * least.
   */
  it('rewrites a 4,800-note part as one undoable edit inside its 100 ms budget', async () => {
    const before = part(BAR);
    const model = monaco.editor.createModel(before, undefined, monaco.Uri.file(`/${PATH}`));
    useTabsStore.getState().openInGroup('primary', {
      path: PATH,
      model,
      savedVersionId: model.getAlternativeVersionId(),
      lineEnding: 'lf',
      hasBom: false,
    });
    const plan = transposition(before);
    const request = vi.fn();

    let fastest = Number.POSITIVE_INFINITY;
    for (let run = 0; run < 5; run += 1) {
      const started = performance.now();
      const outcome = await applyPlan({ request } as never, plan);
      fastest = Math.min(fastest, performance.now() - started);

      expect(outcome).toEqual({ applied: true, files: [PATH] });
      expect(model.getValue()).toBe(plan.changes[0]?.['new-text']);
      await model.undo();
      expect(model.getValue()).toBe(before);
    }
    expect(request).not.toHaveBeenCalled();
    expect(fastest).toBeLessThan(100);
  });
});
