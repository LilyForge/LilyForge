// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The authoring tools' budget: a source highlight under 100 ms after the mapped playback position. The
 * bridge samples a session every 50 ms and answers what sounds in well under a millisecond
 * (`lilyplay::mapping::tests::following_a_pedal_under_two_hundred_thousand_notes_is_inside_the_highlight_budget`),
 * so the editor has the other half. Measured here on real Monaco models against a large case: a
 * tutti of 64 sounding origins spread over 20 open 1,200-line parts, moved on 50 times.
 */

import { act, renderHook } from '@testing-library/react';
import * as monaco from 'monaco-editor';
import { beforeEach, describe, expect, it } from 'vitest';

import { useTabsStore } from '../editor/tabs/tabsStore.js';
import { useProjectStore } from '../stores/projectStore.js';
import { usePlaybackStore, type PlaybackState } from './playbackStore.js';
import { usePlaybackFollowing } from './usePlaybackFollowing.js';

const ROOT = '/scores';
const PARTS = 20;
const LINES = 1_200;
const ORIGINS = 64;
const UPDATES = 50;

function following(step: number): PlaybackState['following'] {
  return {
    state: 'exact',
    unmapped: 0,
    origins: Array.from({ length: ORIGINS }, (_, index) => ({
      evidence: { kind: 'exact' as const },
      position: { path: `${ROOT}/parts/part-${String(index % PARTS)}.ily`, line: 1 + ((step * 7 + index) % (LINES - 2)), character: 2 },
    })),
  } as PlaybackState['following'];
}

describe('following in the editor', () => {
  beforeEach(() => {
    useTabsStore.getState().closeAll();
    for (const model of monaco.editor.getModels()) {
      model.dispose();
    }
    useProjectStore.setState({
      project: { root: ROOT } as unknown as ReturnType<typeof useProjectStore.getState>['project'],
    });
  });

  it('redraws a 64-note tutti across 20 open parts inside half the highlight budget', () => {
    const text = `part = {\n${Array.from({ length: LINES }, () => "  c'4 d'4 e'4 f'4 |\n").join('')}}\n`;
    const models = Array.from({ length: PARTS }, (_, index) => {
      const path = `parts/part-${String(index)}.ily`;
      const model = monaco.editor.createModel(text, undefined, monaco.Uri.file(`${ROOT}/${path}`));
      useTabsStore.getState().openInGroup('primary', {
        path,
        model,
        savedVersionId: model.getAlternativeVersionId(),
        lineEnding: 'lf',
        hasBom: false,
      });
      return model;
    });
    act(() => {
      usePlaybackStore.setState({
        session: { 'build-id': 'build' } as never,
        state: { transport: 'paused', stale: null, following: following(0) } as unknown as PlaybackState,
      });
    });
    renderHook(() => { usePlaybackFollowing(); });

    const durations: number[] = [];
    for (let step = 1; step <= UPDATES; step += 1) {
      const started = performance.now();
      act(() => {
        usePlaybackStore.setState({
          state: { transport: 'paused', stale: null, following: following(step) } as unknown as PlaybackState,
        });
      });
      durations.push(performance.now() - started);
    }
    // The median update: a single slow one is the parallel workers or a collection, not the redraw.
    const median = durations.sort((left, right) => left - right)[Math.floor(UPDATES / 2)] ?? Number.POSITIVE_INFINITY;

    const decorated = models.reduce(
      (count, model) => count + model.getAllDecorations().filter((decoration) => decoration.options.inlineClassName?.includes('lf-playback-follow')).length,
      0,
    );
    expect(decorated).toBe(ORIGINS);
    expect(median).toBeLessThan(50);
  });
});
