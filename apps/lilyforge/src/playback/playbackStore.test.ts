// SPDX-License-Identifier: GPL-3.0-or-later

import { beforeEach, describe, expect, it, vi } from 'vitest';

import { formatDecibels, formatPlaybackTime, latestMidiBuild, usePlaybackStore, type PlaybackSession, type PlaybackState } from './playbackStore.js';

type Listener = (event: { topic: string; payload: unknown }) => void;

function client(request: ReturnType<typeof vi.fn>) {
  let listener: Listener | undefined;
  const bridge = {
    request,
    onEvent: (next: Listener) => {
      listener = next;
      return () => {
        listener = undefined;
      };
    },
  };
  return { bridge: bridge as never, emit: (topic: string, payload: unknown) => listener?.({ topic, payload }) };
}

function state(overrides: Partial<PlaybackState> = {}): PlaybackState {
  return {
    'session-id': '1',
    transport: 'stopped',
    micros: 0,
    'duration-micros': 4_000_000,
    bar: 1,
    beat: 1,
    signature: [4, 4],
    'tempo-bpm': 120,
    'speed-percent': 100,
    'volume-db': 0,
    muted: [],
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
    'artifact-id': 'abc',
    score: 0,
    scores: 1,
    tracks: [],
    following: { state: 'exact', mapped: 3, total: 3 },
    interpretation: {
      mode: 'as-written',
      notice: 'Playing the MIDI LilyPond writes as the score is written.',
    },
    output: { backend: 'synthesizer', 'device-id': 'd', 'device-name': 'Speakers', voice: { kind: 'proofreading' } },
    state: state(),
    ...overrides,
  };
}

describe('playbackStore', () => {
  beforeEach(() => {
    usePlaybackStore.setState({ session: null, state: null, refusal: null, remap: null, busy: false, error: null });
  });

  it('opens a session and takes published states for it only', async () => {
    const request = vi.fn().mockResolvedValue({ status: 'opened', session: session() });
    const { bridge, emit } = client(request);
    usePlaybackStore.getState().init(bridge);

    expect(await usePlaybackStore.getState().open(bridge, '7', 0)).toBe(true);
    expect(request).toHaveBeenCalledWith('playback/open', { 'build-id': '7', score: 0 });

    emit('playback/state', state({ transport: 'playing', micros: 500_000 }));
    expect(usePlaybackStore.getState().state?.micros).toBe(500_000);

    // A state for another session — a late one from before a resume — is not shown.
    emit('playback/state', state({ 'session-id': '9', micros: 1 }));
    expect(usePlaybackStore.getState().state?.micros).toBe(500_000);

    emit('playback/closed', { 'session-id': '1' });
    expect(usePlaybackStore.getState().session).toBeNull();
  });

  it('keeps a refusal to show rather than throwing', async () => {
    const request = vi.fn().mockResolvedValue({
      status: 'refused',
      refusal: { code: 'playback.no-output', message: 'no audio output device is available' },
    });
    const { bridge } = client(request);
    expect(await usePlaybackStore.getState().open(bridge, '7', 0)).toBe(false);
    expect(usePlaybackStore.getState().refusal?.code).toBe('playback.no-output');
  });

  it('sends transport actions for the open session', async () => {
    const request = vi.fn().mockResolvedValue(state({ transport: 'paused', micros: 250_000 }));
    const { bridge } = client(request);
    usePlaybackStore.setState({ session: session() });
    await usePlaybackStore.getState().control(bridge, { action: 'seek', micros: 250_000 });
    expect(request).toHaveBeenCalledWith('playback/control', { 'session-id': '1', action: 'seek', micros: 250_000 });
    expect(usePlaybackStore.getState().state?.transport).toBe('paused');
  });

  it('coalesces seeks to one in flight, sending only the latest of those that waited', async () => {
    const answers: (() => void)[] = [];
    const request = vi.fn(
      (_method: string, params: { micros: number }) =>
        new Promise((resolve) => {
          answers.push(() => {
            resolve(state({ micros: params.micros }));
          });
        }),
    );
    const { bridge } = client(request);
    usePlaybackStore.setState({ session: session() });

    const first = usePlaybackStore.getState().seek(bridge, 100);
    for (const micros of [200, 300, 400]) void usePlaybackStore.getState().seek(bridge, micros);
    expect(request).toHaveBeenCalledTimes(1);

    answers.shift()?.();
    await vi.waitFor(() => {
      expect(request).toHaveBeenCalledTimes(2);
    });
    expect(request).toHaveBeenLastCalledWith('playback/control', { 'session-id': '1', action: 'seek', micros: 400 });
    answers.shift()?.();
    await first;
    expect(request).toHaveBeenCalledTimes(2);
    expect(usePlaybackStore.getState().state?.micros).toBe(400);
  });

  it('keeps the following object while the sounding notes are the same', () => {
    const { bridge, emit } = client(vi.fn());
    usePlaybackStore.getState().init(bridge);
    usePlaybackStore.setState({ session: session() });
    const origin = { position: { path: '/p/score.ly', line: 3, character: 4 }, track: 1, evidence: { kind: 'exact' as const } };
    emit('playback/state', state({ micros: 100, following: { state: 'exact', origins: [origin], unmapped: 0 } }));
    const before = usePlaybackStore.getState().state?.following;
    emit('playback/state', state({ micros: 150, following: { state: 'exact', origins: [{ ...origin }], unmapped: 0 } }));
    expect(usePlaybackStore.getState().state?.micros).toBe(150);
    expect(usePlaybackStore.getState().state?.following).toBe(before);
    emit('playback/state', state({ micros: 200, following: { state: 'exact', origins: [], unmapped: 0 } }));
    expect(usePlaybackStore.getState().state?.following).not.toBe(before);
  });

  it('takes a session reopened under the same id on another output, and a refusal to reopen', () => {
    const { bridge, emit } = client(vi.fn());
    usePlaybackStore.getState().init(bridge);
    usePlaybackStore.setState({ session: session() });

    emit('playback/session', session({ output: { backend: 'synthesizer', 'device-id': 'd', 'device-name': 'Speakers', voice: { kind: 'sound-font', name: 'MuseScore_General' } }, state: state({ micros: 42 }) }));
    expect(usePlaybackStore.getState().session?.output.voice).toEqual({ kind: 'sound-font', name: 'MuseScore_General' });
    expect(usePlaybackStore.getState().state?.micros).toBe(42);

    // A reopening of some other session is not this one's.
    emit('playback/session', session({ 'session-id': '9', 'build-id': 'other' }));
    expect(usePlaybackStore.getState().session?.['build-id']).toBe('7');

    emit('playback/output-refused', { 'session-id': '1', refusal: { code: 'playback.device-not-found', message: 'gone' } });
    expect(usePlaybackStore.getState().refusal?.code).toBe('playback.device-not-found');
    expect(usePlaybackStore.getState().session).not.toBeNull();
  });

  it('coalesces volume changes like seeks', async () => {
    const answers: (() => void)[] = [];
    const request = vi.fn(
      (_method: string, params: { db: number }) =>
        new Promise((resolve) => {
          answers.push(() => {
            resolve(state({ 'volume-db': params.db }));
          });
        }),
    );
    const { bridge } = client(request);
    usePlaybackStore.setState({ session: session() });
    const first = usePlaybackStore.getState().setVolume(bridge, -1);
    for (const db of [-2, -3, -4]) void usePlaybackStore.getState().setVolume(bridge, db);
    expect(request).toHaveBeenCalledTimes(1);
    answers.shift()?.();
    await vi.waitFor(() => {
      expect(request).toHaveBeenCalledTimes(2);
    });
    expect(request).toHaveBeenLastCalledWith('playback/control', { 'session-id': '1', action: 'volume', db: -4 });
    answers.shift()?.();
    await first;
    expect(usePlaybackStore.getState().state?.['volume-db']).toBe(-4);
  });

  it('reports an edited file once per session', () => {
    const request = vi.fn().mockResolvedValue({});
    const { bridge } = client(request);
    usePlaybackStore.setState({ session: session() });
    usePlaybackStore.getState().noteEdit(bridge, '/p/score.ly');
    usePlaybackStore.getState().noteEdit(bridge, '/p/score.ly');
    expect(request).toHaveBeenCalledTimes(1);
  });

  it('resumes with the anchor the editor tracked', async () => {
    const request = vi.fn().mockResolvedValue({ status: 'resumed', session: session({ 'session-id': '2', 'build-id': '8' }), remap: 'anchor' });
    const { bridge } = client(request);
    usePlaybackStore.setState({ session: session() });
    usePlaybackStore.getState().setAnchorProvider(() => ({ path: '/p/score.ly', line: 11, character: 30 }));
    expect(await usePlaybackStore.getState().resume(bridge, '8')).toBe(true);
    expect(request).toHaveBeenCalledWith('playback/resume', {
      'session-id': '1',
      'build-id': '8',
      anchor: { path: '/p/score.ly', line: 11, character: 30 },
    });
    expect(usePlaybackStore.getState().session?.['session-id']).toBe('2');
    expect(usePlaybackStore.getState().remap).toBe('anchor');
    usePlaybackStore.getState().setAnchorProvider(null);
  });
});

describe('helpers', () => {
  it('formats decibels with a sign and a real minus', () => {
    expect(formatDecibels(0)).toBe('0 dB');
    expect(formatDecibels(3)).toBe('+3 dB');
    expect(formatDecibels(-6)).toBe('\u22126 dB');
  });

  it('formats transport time', () => {
    expect(formatPlaybackTime(0)).toBe('0:00.0');
    expect(formatPlaybackTime(83_450_000)).toBe('1:23.4');
  });

  it('finds the newest build of a target that wrote MIDI', () => {
    const history = [
      { id: '3', 'target-id': 'a', outcome: { artifacts: [{ kind: { kind: 'page' } }] } },
      { id: '2', 'target-id': 'a', outcome: { artifacts: [{ kind: { kind: 'midi' } }] } },
      { id: '1', 'target-id': 'b', outcome: { artifacts: [{ kind: { kind: 'midi' } }] } },
    ];
    expect(latestMidiBuild(history, 'a')?.id).toBe('2');
    expect(latestMidiBuild(history, 'c')).toBeUndefined();
  });
});
