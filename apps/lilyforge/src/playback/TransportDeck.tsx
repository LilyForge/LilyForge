// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The transport itself: play/pause and stop, where the playhead is in time and in the music, the
 * speed, and the position slider.
 *
 * # Dragging the position
 *
 * The slider shows the pointer's value while it is held, not the published position: the bridge
 * answers each seek a moment later, and a slider that followed those answers would be pulled back
 * under the pointer. Each move asks the store to seek, and the store coalesces the requests to one
 * in flight (`playbackStore.ts` `seek`). When the drag ends, the pointer's value is kept until the
 * last seek has been answered, so the thumb never flickers back to where playback was.
 */

import { useCallback, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Slider, SliderThumb, SliderTrack } from 'react-aria-components';

import { useBridgeClient } from '../bridge/BridgeContext.js';
import { Button, Select, Tooltip } from '../design-system/primitives/index.js';
import { ICONS } from '../design-system/icons.js';
import { formatDecibels, formatPlaybackTime, usePlaybackStore, type PlaybackState } from './playbackStore.js';

const SPEEDS = [25, 50, 75, 100, 125, 150, 200] as const;

const PlayIcon = ICONS.play;
const PauseIcon = ICONS.pause;
const StopIcon = ICONS.stop;
const CloseIcon = ICONS.close;
const VolumeIcon = ICONS.sound;


export interface TransportDeckProps {
  state: PlaybackState | null;
  /** Whether the output is LilyForge's own synthesizer — the only one whose volume it controls. */
  volumeAvailable?: boolean;
}

export function TransportDeck({ state, volumeAvailable = true }: TransportDeckProps): React.JSX.Element {
  const { t } = useTranslation();
  const client = useBridgeClient();
  const store = usePlaybackStore;

  /** The pointer's position while the slider is held, in microseconds. */
  const [scrub, setScrub] = useState<number | null>(null);
  /** Which drag a pending release belongs to, so an answer to an old drag cannot end a new one. */
  const dragGeneration = useRef(0);

  /** The volume while its slider is held: shown at once, sent coalesced. */
  const [volumeDrag, setVolumeDrag] = useState<number | null>(null);
  const volume = volumeDrag ?? state?.['volume-db'] ?? 0;

  const playing = state?.transport === 'playing';
  const duration = state?.['duration-micros'] ?? 0;
  const micros = scrub ?? state?.micros ?? 0;
  const speedItems = useMemo(() => SPEEDS.map((speed) => ({ id: String(speed), label: `${String(speed)} %` })), []);

  const onScrub = useCallback(
    (seconds: number) => {
      if (!client) return;
      const target = Math.round(seconds * 1_000_000);
      dragGeneration.current += 1;
      setScrub(target);
      void store.getState().seek(client, target);
    },
    [client, store],
  );

  const onCommit = useCallback(
    (seconds: number) => {
      if (!client) return;
      const target = Math.round(seconds * 1_000_000);
      const generation = dragGeneration.current;
      setScrub(target);
      void store
        .getState()
        .seek(client, target)
        .finally(() => {
          if (dragGeneration.current === generation) setScrub(null);
        });
    },
    [client, store],
  );

  return (
    <div className="lf-transport" role="group" aria-label={t('playback.transport')}>
      <div className="lf-transport__row">
        <div className="lf-transport__buttons">
          <Tooltip content={playing ? t('playback.pause') : t('playback.play')}>
            <Button
              variant="primary"
              isIconOnly
              className="lf-transport__play"
              aria-label={playing ? t('playback.pause') : t('playback.play')}
              isDisabled={!client}
              onPress={() => {
                if (client) void store.getState().control(client, { action: playing ? 'pause' : 'play' });
              }}
            >
              {playing ? <PauseIcon aria-hidden="true" /> : <PlayIcon aria-hidden="true" />}
            </Button>
          </Tooltip>
          <Tooltip content={t('playback.stop')}>
            <Button
              variant="ghost"
              isIconOnly
              aria-label={t('playback.stop')}
              isDisabled={!client}
              onPress={() => {
                if (client) void store.getState().control(client, { action: 'stop' });
              }}
            >
              <StopIcon aria-hidden="true" />
            </Button>
          </Tooltip>
        </div>

        <div className="lf-transport__clock lf-numeric" aria-live="off">
          <span className="lf-transport__now">{formatPlaybackTime(micros)}</span>
          <span className="lf-transport__duration">/ {formatPlaybackTime(duration)}</span>
        </div>

        {state ? (
          <dl
            className="lf-transport__readout lf-numeric"
            aria-label={t('playback.position', {
              bar: state.bar,
              beat: state.beat,
              signature: `${String(state.signature[0])}/${String(state.signature[1])}`,
              tempo: Math.round(state['tempo-bpm']),
            })}
          >
            <div className="lf-transport__cell">
              <dt className="lf-label-micro">{t('playback.bar')}</dt>
              <dd>{state.bar}</dd>
            </div>
            <div className="lf-transport__cell">
              <dt className="lf-label-micro">{t('playback.beat')}</dt>
              <dd>{state.beat}</dd>
            </div>
            <div className="lf-transport__cell">
              <dt className="lf-label-micro">{t('playback.meter')}</dt>
              <dd>{`${String(state.signature[0])}/${String(state.signature[1])}`}</dd>
            </div>
            <div className="lf-transport__cell">
              <dt className="lf-label-micro">{t('playback.tempo')}</dt>
              <dd>{`♩ ${String(Math.round(state['tempo-bpm']))}`}</dd>
            </div>
          </dl>
        ) : null}

        <div className="lf-transport__end">
          {volumeAvailable ? (
            <Slider
              className="lf-volume"
              aria-label={t('playback.volume')}
              minValue={-30}
              maxValue={12}
              step={1}
              value={volume}
              formatOptions={{ signDisplay: 'exceptZero' }}
              isDisabled={!client}
              onChange={(db) => {
                setVolumeDrag(db);
                if (client) void store.getState().setVolume(client, db);
              }}
              onChangeEnd={(db) => {
                if (!client) {
                  setVolumeDrag(null);
                  return;
                }
                void store
                  .getState()
                  .setVolume(client, db)
                  .finally(() => {
                    setVolumeDrag(null);
                  });
              }}
            >
              <VolumeIcon aria-hidden="true" className="lf-volume__icon" />
              <SliderTrack className="lf-volume__track">
                {({ state: slider }) => (
                  <>
                    <div className="lf-volume__fill" style={{ width: `${String(slider.getThumbPercent(0) * 100)}%` }} />
                    <SliderThumb className="lf-volume__thumb" />
                  </>
                )}
              </SliderTrack>
              <span className="lf-volume__value lf-numeric" aria-hidden="true">
                {formatDecibels(volume)}
              </span>
            </Slider>
          ) : null}
          <Select
            variant="bare"
            label={t('playback.speed')}
            items={speedItems}
            value={String(state?.['speed-percent'] ?? 100)}
            onChange={(key) => {
              if (client) void store.getState().control(client, { action: 'speed', percent: Number(key) });
            }}
          />
          <Tooltip content={t('playback.close')}>
            <Button
              variant="ghost"
              size="sm"
              isIconOnly
              aria-label={t('playback.close')}
              isDisabled={!client}
              onPress={() => {
                if (client) void store.getState().close(client);
              }}
            >
              <CloseIcon aria-hidden="true" />
            </Button>
          </Tooltip>
        </div>
      </div>

      <Slider
        className="lf-seek"
        aria-label={t('playback.seek')}
        minValue={0}
        maxValue={Math.max(duration, 1) / 1_000_000}
        step={0.01}
        value={Math.min(micros, duration) / 1_000_000}
        formatOptions={{ style: 'unit', unit: 'second', maximumFractionDigits: 1 }}
        isDisabled={!client || duration === 0}
        onChange={onScrub}
        onChangeEnd={onCommit}
      >
        <SliderTrack className="lf-seek__track">
          {({ state: slider }) => (
            <>
              <div className="lf-seek__rail" />
              <div className="lf-seek__fill" style={{ width: `${String(slider.getThumbPercent(0) * 100)}%` }} />
              <SliderThumb className="lf-seek__thumb" />
            </>
          )}
        </SliderTrack>
      </Slider>
    </div>
  );
}
