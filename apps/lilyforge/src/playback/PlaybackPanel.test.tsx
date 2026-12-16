// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The transport's states in words: nothing to play, a session following exactly, a partial or
 * unavailable mapping with its reason, and a stale artifact that offers to resume. No state is
 * colour-only, and no stale artifact is shown without its warning.
 */

import { afterEach, describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import type { IDockviewPanelProps } from 'dockview-react';
import type { buildQueue } from '@lilyforge/lilybridge-client';

import { PlaybackPanel } from './PlaybackPanel.js';
import { usePlaybackStore, type PlaybackSession, type PlaybackState } from './playbackStore.js';
import { useBuildStore } from '../stores/buildStore.js';
import { useTargetStore } from '../stores/targetStore.js';

const props = {} as IDockviewPanelProps;

function build(id: string): buildQueue.BuildHistoryEntryDto {
  return {
    id,
    'target-id': 'score.ly@preview',
    'entry-name': 'Score',
    outcome: { artifacts: [{ id: `midi-${id}`, kind: { kind: 'midi' } }] },
  } as unknown as buildQueue.BuildHistoryEntryDto;
}

function state(overrides: Partial<PlaybackState> = {}): PlaybackState {
  return {
    'session-id': '1',
    transport: 'paused',
    micros: 1_500_000,
    'duration-micros': 8_000_000,
    bar: 2,
    beat: 1,
    signature: [4, 4],
    'tempo-bpm': 90,
    'speed-percent': 100,
    'volume-db': 0,
    muted: [1],
    soloed: [],
    'late-blocks': 0,
    following: { state: 'exact', origins: [], unmapped: 0 },
    ...overrides,
  };
}

function session(overrides: Partial<PlaybackSession> = {}): PlaybackSession {
  return {
    'session-id': '1',
    'build-id': '7',
    'target-id': 'score.ly@preview',
    'artifact-id': 'midi-7',
    score: 0,
    scores: 1,
    tracks: [
      { index: 0, name: null, instrument: null, channels: [], notes: 0 },
      { index: 1, name: 'fl:', instrument: 'flute', channels: [1], notes: 11 },
    ],
    following: { state: 'partial', mapped: 15, total: 15 },
    interpretation: {
      mode: 'as-written',
      notice: 'Playing the MIDI LilyPond writes as the score is written.',
    },
    output: { backend: 'synthesizer', 'device-id': 'd', 'device-name': 'Speakers', voice: { kind: 'proofreading' } },
    state: state(),
    ...overrides,
  };
}

afterEach(() => {
  usePlaybackStore.setState({ session: null, state: null, refusal: null, remap: null, busy: false, error: null });
  useBuildStore.setState({ history: [] });
});

describe('PlaybackPanel', () => {
  it('says when there is nothing to play', () => {
    render(<PlaybackPanel {...props} />);
    expect(screen.getByText('No MIDI file for this target yet')).toBeInTheDocument();
  });

  it('offers the newest MIDI build of the preview target', () => {
    useTargetStore.setState({ activeTargetId: 'score.ly@preview', pinnedTargetId: null });
    useBuildStore.setState({ history: [build('7')] });
    render(<PlaybackPanel {...props} />);
    expect(screen.getByRole('button', { name: 'Open Score' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rebuild with following' })).toBeInTheDocument();
  });

  it('shows the transport, following in words, and pressed mute state', () => {
    usePlaybackStore.setState({ session: session(), state: state() });
    render(<PlaybackPanel {...props} />);
    expect(screen.getByRole('group', { name: 'Transport' })).toBeInTheDocument();
    expect(screen.getByText('0:01.5')).toBeInTheDocument();
    expect(screen.getByText('/ 0:08.0')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    expect(screen.getByRole('slider', { name: 'Position' })).toBeInTheDocument();
    expect(screen.getByLabelText('Bar 2, beat 1 · 4/4 · ♩ = 90')).toBeInTheDocument();
    expect(screen.getByRole('slider', { name: 'Volume' })).toHaveValue('0');
    expect(screen.getByText('Following: exact')).toBeInTheDocument();
    // The conductor track strikes nothing and is not listed.
    expect(screen.getAllByRole('listitem')).toHaveLength(1);
    expect(screen.getByRole('button', { name: 'Mute fl' })).toHaveAttribute('aria-pressed', 'true');
  });

  it('offers no volume for an external MIDI port, whose level LilyForge does not control', () => {
    usePlaybackStore.setState({
      session: session({ output: { backend: 'midi-port', 'device-id': 'p', 'device-name': 'IAC Bus 1', voice: { kind: 'external' } } }),
      state: state(),
    });
    render(<PlaybackPanel {...props} />);
    expect(screen.queryByRole('slider', { name: 'Volume' })).toBeNull();
  });

  /* The mode is a sentence a proofreader reads, not a tooltip — and in the
     interpreted mode it says the thing that changes what they are checking, which is that repeats
     are unfolded. */
  it('says which reading is playing and offers the other one', () => {
    usePlaybackStore.setState({ session: session(), state: state() });
    render(<PlaybackPanel {...props} />);
    expect(screen.getByRole('heading', { name: 'What you hear' })).toBeInTheDocument();
    expect(screen.getByText('As written')).toBeInTheDocument();
    expect(screen.getByText(/as the score is written/)).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: "Play LilyPond's interpretation" }),
    ).toBeInTheDocument();
  });

  it('says that the interpreted mode unfolds repeats, and repeats what the build could not do', () => {
    usePlaybackStore.setState({
      session: session({
        interpretation: {
          mode: 'interpreted',
          notice:
            "Playing LilyPond's own interpretation. Repeats are unfolded, so what is heard is longer than what is printed.",
          caveat: 'LilyForge: articulate.ly is not installed (looked for `articulate.ly`).',
        },
      }),
      state: state(),
    });
    render(<PlaybackPanel {...props} />);
    expect(screen.getByText('Interpreted')).toBeInTheDocument();
    expect(screen.getByText(/Repeats are unfolded/)).toBeInTheDocument();
    expect(screen.getByText(/articulate\.ly is not installed/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Play as written' })).toBeInTheDocument();
  });

  it('warns about a stale artifact and offers to resume in the newer build', () => {
    useTargetStore.setState({ activeTargetId: 'score.ly@preview', pinnedTargetId: null });
    useBuildStore.setState({ history: [build('8'), build('7')] });
    usePlaybackStore.setState({
      session: session(),
      state: state({ stale: { reason: 'newer-build', 'build-id': '8' }, following: { state: 'unavailable', origins: [], unmapped: 0 } }),
    });
    render(<PlaybackPanel {...props} />);
    expect(screen.getByRole('alert')).toHaveTextContent('no longer the current source');
    expect(screen.getByRole('button', { name: 'Resume in the new build' })).toBeInTheDocument();
    expect(screen.getByText('Following: unavailable')).toBeInTheDocument();
  });
});
