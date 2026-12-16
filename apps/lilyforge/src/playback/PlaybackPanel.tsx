// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The proofreading transport.
 *
 * One target at a time — the Preview's — and one session: its newest build that wrote a MIDI file.
 * Every state this panel shows is one the bridge reported, in words as well as colour: no MIDI yet,
 * no output, following exact, partial, ambiguous or unavailable and why, the artifact stale and
 * why. The buttons are ordinary buttons: Space and Enter operate them, and the palette offers the
 * same actions as commands.
 */

import { useCallback, useEffect, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import type { IDockviewPanelProps } from 'dockview-react';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button } from '../design-system/primitives/index.js';
import { EmptyState, StatusChip, type StatusChipTone } from '../design-system/composites/index.js';
import { useBuildStore } from '../stores/buildStore.js';
import { previewTargetId, useTargetStore } from '../stores/targetStore.js';
import { latestMidiBuild, usePlaybackStore } from './playbackStore.js';
import { TransportDeck } from './TransportDeck.js';
import { useInterpretationSwitch } from './useInterpretationSwitch.js';
import { useRebuildWithFollowing } from './useRebuildWithFollowing.js';
import './PlaybackPanel.css';

type Translate = (key: string, options?: Record<string, unknown>) => string;

/* eslint-disable no-restricted-syntax -- presentation-only: a tone, a label and a message for
   states and refusal codes the bridge already decided; nothing here classifies anything. */
function followingTone(state: string): StatusChipTone {
  switch (state) {
    case 'exact':
      return 'verified';
    case 'partial':
      return 'inferred';
    case 'ambiguous':
      return 'warning';
    default:
      return 'unresolved';
  }
}

/** The label per following state. A `switch`, not a template key, so `i18next-cli` sees every key. */
function followingLabel(t: Translate, state: string): string {
  switch (state) {
    case 'exact':
      return t('playback.following.exact');
    case 'partial':
      return t('playback.following.partial');
    case 'ambiguous':
      return t('playback.following.ambiguous');
    default:
      return t('playback.following.unavailable');
  }
}

function refusalMessage(t: Translate, code: string, message: string): string {
  switch (code) {
    case 'playback.no-artifact':
      return t('playback.refused.noArtifact');
    case 'playback.no-output':
      return t('playback.refused.noOutput');
    case 'playback.device-not-found':
      return t('playback.refused.deviceNotFound');
    case 'playback.unsupported-file':
      return t('playback.refused.unsupported', { message });
    default:
      return t('playback.refused.other', { message });
  }
}
/* eslint-enable no-restricted-syntax */

export function PlaybackPanel(_props: IDockviewPanelProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const history = useBuildStore((store) => store.history);
  const targetId = useTargetStore(previewTargetId);
  const session = usePlaybackStore((store) => store.session);
  const state = usePlaybackStore((store) => store.state);
  const refusal = usePlaybackStore((store) => store.refusal);
  const remap = usePlaybackStore((store) => store.remap);
  const busy = usePlaybackStore((store) => store.busy);
  const error = usePlaybackStore((store) => store.error);
  const store = usePlaybackStore;
  const rebuildWithFollowing = useRebuildWithFollowing();
  const switchInterpretation = useInterpretationSwitch();

  useEffect(() => {
    if (client) {
      store.getState().init(client);
    }
  }, [client, store]);

  const latest = useMemo(
    () => (targetId ? latestMidiBuild(history, targetId) : history.find((entry) => entry.outcome.artifacts.some((a) => a.kind.kind === 'midi'))),
    [history, targetId],
  );
  const newerBuild = latest && session && latest.id !== session['build-id'] ? latest : undefined;

  const open = useCallback(() => {
    if (client && latest) {
      void store.getState().open(client, latest.id, 0);
    }
  }, [client, latest, store]);

  const control = store.getState().control;

  if (!session) {
    return (
      <div className="lf-playback">
        {latest ? (
          <div className="lf-panel-toolbar lf-playback__toolbar">
            <Button variant="primary" size="sm" isDisabled={!client || busy} onPress={open}>
              {t('playback.open', { name: latest['entry-name'] })}
            </Button>
            <Button variant="ghost" size="sm" isDisabled={!client} onPress={rebuildWithFollowing}>
              {t('playback.rebuildWithFollowing')}
            </Button>
          </div>
        ) : null}
        {refusal ? (
          <p className="lf-playback__message" role="alert">
            {refusalMessage(t, refusal.code, refusal.message)}
          </p>
        ) : null}
        {error ? (
          <p className="lf-playback__message" role="alert">
            {error}
          </p>
        ) : null}
        {latest ? null : (
          <EmptyState icon="file-music" message={t('playback.empty')} hint={t('playback.emptyHint')} />
        )}
      </div>
    );
  }

  const following = state?.following;
  const summary = session.following;
  const voice = session.output.voice;
  const stale = state?.stale;

  return (
    <div className="lf-playback">
      {stale ? (
        <div className="lf-playback__stale" role="alert">
          <span>
            {stale.reason === 'newer-build' ? t('playback.stale.newerBuild') : t('playback.stale.sourceEdited')}
          </span>
          {newerBuild ? (
            <Button
              variant="primary"
              size="sm"
              isDisabled={!client || busy}
              onPress={() => {
                if (client) void store.getState().resume(client, newerBuild.id);
              }}
            >
              {t('playback.resume')}
            </Button>
          ) : (
            <Button variant="secondary" size="sm" isDisabled={!client} onPress={rebuildWithFollowing}>
              {t('playback.rebuildWithFollowing')}
            </Button>
          )}
        </div>
      ) : null}

      <TransportDeck state={state} volumeAvailable={session.output.backend === 'synthesizer'} />

      {/* Which reading is playing, and — interpreted — that repeats are
          unfolded, in a sentence a proofreader reads rather than a tooltip they might not open. */}
      <section className="lf-playback__interpretation" aria-labelledby="lf-playback-hearing">
        <h3 id="lf-playback-hearing" className="lf-label-micro lf-playback__heading">
          {t('playback.interpretation.heading')}
        </h3>
        <div className="lf-playback__interpretation-row">
          <StatusChip
            tone={session.interpretation.mode === 'interpreted' ? 'inferred' : 'verified'}
            label={
              session.interpretation.mode === 'interpreted'
                ? t('playback.interpretation.interpreted')
                : t('playback.interpretation.asWritten')
            }
          />
          <Button
            variant="secondary"
            size="sm"
            isDisabled={!client || busy}
            onPress={() => {
              switchInterpretation(session.interpretation.mode === 'interpreted' ? 'as-written' : 'interpreted');
            }}
          >
            {session.interpretation.mode === 'interpreted'
              ? t('playback.interpretation.switchToAsWritten')
              : t('playback.interpretation.switchToInterpreted')}
          </Button>
        </div>
        <p className="lf-playback__interpretation-notice">
          {session.interpretation.mode === 'interpreted'
            ? t('playback.interpretation.notice.interpreted')
            : t('playback.interpretation.notice.asWritten')}
        </p>
        {session.interpretation.caveat ? (
          <p className="lf-playback__message" role="status">
            {session.interpretation.caveat}
          </p>
        ) : null}
      </section>

      <div className="lf-playback__status">
        <StatusChip
          tone={followingTone(following?.state ?? summary.state)}
          label={followingLabel(t, following?.state ?? summary.state)}
          detail={
            summary.reason ??
            t('playback.following.coverage', { mapped: summary.mapped, total: summary.total })
          }
        />
        <span className="lf-playback__output">
          {t('playback.output', { device: session.output['device-name'] })}
          {' · '}
          {voice.kind === 'sound-font'
            ? t('playback.voice.soundFont', { name: voice.name })
            : voice.kind === 'external'
              ? t('playback.voice.external')
              : t('playback.voice.proofreading')}
        </span>
        {voice.kind === 'proofreading' && voice['fallback-reason'] ? (
          <StatusChip tone="warning" label={t('playback.voice.fallback')} detail={voice['fallback-reason']} />
        ) : null}
        {state?.fault ? (
          <StatusChip tone="warning" label={t('playback.deviceLost')} />
        ) : null}
        {remap ? (
          <span className="lf-playback__remap" role="status">
            {remap === 'anchor'
              ? t('playback.remap.anchor')
              : remap === 'anchor-nearest'
                ? t('playback.remap.anchorNearest')
                : remap === 'nearest-verified'
                  ? t('playback.remap.nearestVerified')
                  : t('playback.remap.start')}
          </span>
        ) : null}
      </div>

      {refusal ? (
        <p className="lf-playback__message" role="alert">
          {refusalMessage(t, refusal.code, refusal.message)}
        </p>
      ) : null}

      <section className="lf-playback__mixer" aria-labelledby="lf-playback-tracks-heading">
        <h3 id="lf-playback-tracks-heading" className="lf-label-micro lf-playback__heading">
          {t('playback.tracks')}
        </h3>
        <ul className="lf-playback__tracks" aria-label={t('playback.tracks')}>
          {session.tracks
            .filter((track) => track.notes > 0)
            .map((track) => {
              // LilyPond names a track `staff:` or `staff:voice`; an unnamed staff leaves only the colon.
              const staff = track.name?.replace(/:.*$/, '') ?? '';
              const name =
                staff.length > 0 ? staff : (track.instrument ?? t('playback.trackUnnamed', { index: track.index }));
              const muted = state?.muted.includes(track.index) ?? false;
              const soloed = state?.soloed.includes(track.index) ?? false;
              const silenced = muted || (state !== null && state.soloed.length > 0 && !soloed);
              return (
                <li
                  key={track.index}
                  className={['lf-playback__track', silenced ? 'lf-playback__track--silent' : null].filter(Boolean).join(' ')}
                >
                  <span className="lf-playback__track-name">{name}</span>
                  <span className="lf-playback__track-detail">{track.instrument ?? ''}</span>
                  <span className="lf-playback__toggles">
                    <Button
                      variant="ghost"
                      size="sm"
                      isIconOnly
                      className="lf-playback__toggle lf-playback__toggle--mute"
                      aria-pressed={muted}
                      aria-label={t('playback.mute', { name })}
                      onPress={() => {
                        if (client) void control(client, { action: 'mute', track: track.index, muted: !muted });
                      }}
                    >
                      M
                    </Button>
                    <Button
                      variant="ghost"
                      size="sm"
                      isIconOnly
                      className="lf-playback__toggle lf-playback__toggle--solo"
                      aria-pressed={soloed}
                      aria-label={t('playback.solo', { name })}
                      onPress={() => {
                        if (client) void control(client, { action: 'solo', track: track.index, soloed: !soloed });
                      }}
                    >
                      S
                    </Button>
                  </span>
                </li>
              );
            })}
        </ul>
      </section>
    </div>
  );
}
