// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * MIDI proofreading, as the IDE drives it.
 *
 * Nothing here schedules, times, maps or decides staleness: the bridge's `playback` domain and
 * `lilyplay` behind it do (ADR-0004, ADR-0012). This store holds what the bridge last said —
 * the session it opened and the state it publishes on `playback/state` — and turns the transport's
 * buttons into `playback/control` requests.
 *
 * # The anchor
 *
 * When a session goes stale — a file it was built from was edited, or a newer build finished — the
 * position a proofreader was listening to has to survive the edit to be resumed. The bridge can
 * only say where a note *was*; the editor knows where it *is now*. `following.ts` therefore turns
 * the first highlighted origin into a Monaco decoration that moves with the text, and `resume`
 * sends that decoration's current position as the anchor the bridge remaps by.
 */

import { create } from 'zustand';
import type {
  playbackLocateResult,
  playbackOutputRefused,
  playbackOpen,
  playbackOpenResult,
  playbackOutputsResult,
  playbackResumeResult,
  playbackState,
} from '@lilyforge/lilybridge-client';
import { BridgeRequestError } from '@lilyforge/lilybridge-client';

import type { BridgeClient } from '../bridge/client.js';
import { log } from '../log.js';

export type PlaybackSession = playbackOpenResult.PlaybackSessionDto;
export type PlaybackState = playbackState.PlaybackStateDto;
export type PlaybackOutputs = playbackOutputsResult.PlaybackOutputsDto;
export type PlaybackRefusal = playbackOpenResult.PlaybackRefusalDto;
export type PlaybackRemap = Extract<playbackResumeResult.PlaybackResumeResultDto, { status: 'resumed' }>['remap'];
export type SourcePosition = playbackState.SourcePositionDto;
/** Which reading of the score a session plays. */
export type Interpretation = PlaybackSession['interpretation']['mode'];
export type OutputChoice = playbackOpen.PlaybackOutputChoiceDto;
export type PlaybackAction =
  | { action: 'play' }
  | { action: 'pause' }
  | { action: 'stop' }
  | { action: 'seek'; micros: number }
  | { action: 'speed'; percent: number }
  | { action: 'volume'; db: number }
  | { action: 'mute'; track: number; muted: boolean }
  | { action: 'solo'; track: number; soloed: boolean };

/** Where the anchor is now, supplied by `following.ts` — `null` when no editor tracks one. */
type AnchorProvider = () => SourcePosition | null;

export interface PlaybackStore {
  outputs: PlaybackOutputs | null;
  session: PlaybackSession | null;
  state: PlaybackState | null;
  /** Why the last open or resume was refused, until the next attempt. */
  refusal: PlaybackRefusal | null;
  /** How the last resume chose its position. */
  remap: PlaybackRemap | null;
  busy: boolean;
  error: string | null;

  init: (client: BridgeClient) => void;
  loadOutputs: (client: BridgeClient) => Promise<void>;
  /** Open `score` of `buildId`; without `output`, the `playback.*` settings choose it. */
  open: (client: BridgeClient, buildId: string, score: number, output?: OutputChoice) => Promise<boolean>;
  control: (client: BridgeClient, action: PlaybackAction) => Promise<void>;
  /**
   * Seek to `micros`, coalesced: at most one seek travels to the bridge at a time, and a request
   * made while one is in flight replaces any still waiting. A dragged slider asks dozens of times a
   * second; only the latest position is worth sending, and a queue of stale ones is what would
   * saturate the bridge and the webview behind it.
   */
  seek: (client: BridgeClient, micros: number) => Promise<void>;
  /** Set the output volume in decibels, coalesced the way `seek` is: a dragged slider sends only
   * the latest value once the one in flight is answered. */
  setVolume: (client: BridgeClient, db: number) => Promise<void>;
  /** When the note at `position` sounds; `null` without a session. */
  locate: (client: BridgeClient, position: SourcePosition) => Promise<playbackLocateResult.PlaybackLocateResultDto | null>;
  /** Tell the bridge a file changed in the editor. Idempotent; the bridge decides relevance. */
  noteEdit: (client: BridgeClient, path: string) => void;
  resume: (client: BridgeClient, buildId: string) => Promise<boolean>;
  close: (client: BridgeClient) => Promise<void>;
  setAnchorProvider: (provider: AnchorProvider | null) => void;
}

let subscribedClient: BridgeClient | undefined;
let unsubscribe: (() => void) | undefined;
let anchorProvider: AnchorProvider | null = null;
/** Paths already reported for the current session, so typing does not send a request per key. */
let reportedEdits = new Set<string>();
/**
 * One request in flight per kind, the newest waiting behind it and replacing any older one that
 * waited: what a dragged slider needs, so the bridge answers the position or level the pointer is
 * at rather than every one it passed through.
 */
function coalesced(send: (client: BridgeClient, value: number) => Promise<void>) {
  let pending: { client: BridgeClient; value: number } | null = null;
  let inFlight: Promise<void> | null = null;
  return (client: BridgeClient, value: number): Promise<void> => {
    pending = { client, value };
    inFlight ??= (async () => {
      while (pending) {
        const next: { client: BridgeClient; value: number } = pending;
        pending = null;
        await send(next.client, next.value);
      }
      inFlight = null;
    })();
    return inFlight;
  };
}

/** Whether two `following` values describe the same sounding origins. */
function sameFollowing(left: PlaybackState['following'], right: PlaybackState['following']): boolean {
  if (left.state !== right.state || left.unmapped !== right.unmapped || left.origins.length !== right.origins.length) {
    return false;
  }
  return left.origins.every((origin, index) => {
    const other = right.origins[index];
    return (
      origin.track === other?.track &&
      origin.evidence.kind === other.evidence.kind &&
      origin.position.path === other.position.path &&
      origin.position.line === other.position.line &&
      origin.position.character === other.position.character
    );
  });
}

/**
 * `next`, keeping the previous state's `following` object when it says the same thing. The bridge
 * publishes every 50 ms while the playhead moves, but the sounding notes change far less often; a
 * stable reference is what lets the editor and preview highlights redraw only when they change.
 */
function withStableFollowing(previous: PlaybackState | null, next: PlaybackState): PlaybackState {
  return previous && sameFollowing(previous.following, next.following) ? { ...next, following: previous.following } : next;
}

function message(error: unknown): string {
  return error instanceof BridgeRequestError ? error.message : String(error);
}

export const usePlaybackStore = create<PlaybackStore>((set, get) => ({
  outputs: null,
  session: null,
  state: null,
  refusal: null,
  remap: null,
  busy: false,
  error: null,

  init: (client) => {
    if (subscribedClient === client) {
      return;
    }
    unsubscribe?.();
    subscribedClient = client;
    unsubscribe = client.onEvent((event) => {
      if (event.topic === 'playback/state') {
        const state = event.payload as PlaybackState;
        // A state for a session this store no longer holds (closed a moment ago, replaced by a
        // resume) is dropped rather than shown against the wrong session.
        if (get().session?.['session-id'] === state['session-id']) {
          set({ state: withStableFollowing(get().state, state) });
        }
        return;
      }
      // The session reopened on the output a changed `playback.*` setting names, under the same id.
      if (event.topic === 'playback/session') {
        const session = event.payload as PlaybackSession;
        if (get().session?.['session-id'] === session['session-id']) {
          set({ session, state: withStableFollowing(get().state, session.state), refusal: null });
        }
        return;
      }
      // A changed setting named an output that would not open; the session kept the one it had.
      if (event.topic === 'playback/output-refused') {
        const refused = event.payload as playbackOutputRefused.PlaybackOutputRefusedDto;
        if (get().session?.['session-id'] === refused['session-id']) {
          set({ refusal: refused.refusal });
        }
        return;
      }
      if (event.topic === 'playback/closed') {
        const closed = (event.payload as { 'session-id': string })['session-id'];
        if (get().session?.['session-id'] === closed) {
          set({ session: null, state: null });
        }
      }
    });
  },

  loadOutputs: async (client) => {
    try {
      const outputs = await client.request<undefined, PlaybackOutputs>('playback/outputs', undefined);
      set({ outputs });
    } catch (error) {
      set({ error: message(error) });
    }
  },

  open: async (client, buildId, score, output) => {
    set({ busy: true, refusal: null, remap: null, error: null });
    try {
      const result = await client.request<object, playbackOpenResult.PlaybackOpenResultDto>('playback/open', {
        'build-id': buildId,
        score,
        ...(output ? { output } : {}),
      });
      if (result.status === 'opened') {
        reportedEdits = new Set();
        set({ session: result.session, state: result.session.state, busy: false });
        return true;
      }
      set({ refusal: result.refusal, busy: false });
      return false;
    } catch (error) {
      set({ error: message(error), busy: false });
      return false;
    }
  },

  control: async (client, action) => {
    const session = get().session;
    if (!session) {
      return;
    }
    try {
      const state = await client.request<object, PlaybackState>('playback/control', {
        'session-id': session['session-id'],
        ...action,
      });
      if (get().session?.['session-id'] === state['session-id']) {
        set({ state: withStableFollowing(get().state, state) });
      }
    } catch (error) {
      log.warn('playback', 'playback/control failed', error);
      set({ error: message(error) });
    }
  },

  seek: coalesced((client, micros) => get().control(client, { action: 'seek', micros })),

  setVolume: coalesced((client, db) => get().control(client, { action: 'volume', db })),

  locate: async (client, position) => {
    const session = get().session;
    if (!session) {
      return null;
    }
    try {
      return await client.request<object, playbackLocateResult.PlaybackLocateResultDto>('playback/locate', {
        'session-id': session['session-id'],
        position,
      });
    } catch (error) {
      set({ error: message(error) });
      return null;
    }
  },

  noteEdit: (client, path) => {
    if (!get().session || reportedEdits.has(path)) {
      return;
    }
    reportedEdits.add(path);
    client.request('playback/source-edited', { path }).catch((error: unknown) => {
      log.warn('playback', 'playback/source-edited failed', error);
    });
  },

  resume: async (client, buildId) => {
    const session = get().session;
    if (!session) {
      return false;
    }
    set({ busy: true, refusal: null, error: null });
    const anchor = anchorProvider?.() ?? null;
    try {
      const result = await client.request<object, playbackResumeResult.PlaybackResumeResultDto>('playback/resume', {
        'session-id': session['session-id'],
        'build-id': buildId,
        ...(anchor ? { anchor } : {}),
      });
      if (result.status === 'resumed') {
        reportedEdits = new Set();
        set({ session: result.session, state: result.session.state, remap: result.remap, busy: false });
        return true;
      }
      set({ refusal: result.refusal, busy: false });
      return false;
    } catch (error) {
      set({ error: message(error), busy: false });
      return false;
    }
  },

  close: async (client) => {
    const session = get().session;
    if (!session) {
      return;
    }
    set({ session: null, state: null, remap: null });
    try {
      await client.request('playback/close', { 'session-id': session['session-id'] });
    } catch (error) {
      log.warn('playback', 'playback/close failed', error);
    }
  },

  setAnchorProvider: (provider) => {
    anchorProvider = provider;
  },
}));

/** `−6 dB`, `0 dB`, `+3 dB`: signed, with a real minus sign. */
export function formatDecibels(db: number): string {
  if (db === 0) return '0 dB';
  return `${db > 0 ? '+' : '\u2212'}${String(Math.abs(db))} dB`;
}

/** `m:ss.s` for a transport display. */
export function formatPlaybackTime(micros: number): string {
  const tenths = Math.floor(micros / 100_000);
  const minutes = Math.floor(tenths / 600);
  const seconds = Math.floor((tenths % 600) / 10);
  return `${String(minutes)}:${String(seconds).padStart(2, '0')}.${String(tenths % 10)}`;
}

/** The newest build of `targetId` in `history` that wrote a MIDI file, if any. */
export function latestMidiBuild<T extends { id: string; 'target-id': string; outcome: { artifacts: { kind: { kind: string } }[] } }>(
  history: readonly T[],
  targetId: string,
): T | undefined {
  return history.find(
    (entry) => entry['target-id'] === targetId && entry.outcome.artifacts.some((artifact) => artifact.kind.kind === 'midi'),
  );
}
