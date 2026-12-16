// SPDX-License-Identifier: MIT OR Apache-2.0

//! One merged, time-ordered list of the channel events a file plays, with what a seek needs.
//!
//! [`MidiTimeline`] is immutable once built and is shared (`Arc`) between the transport and a
//! backend's real-time side. Everything a seek has to recover — the programs, controllers and pitch
//! bend in force, and the notes still sounding — is computable from a [`ChaseState`] without
//! allocation: the timeline stores a checkpoint every [`CHECKPOINT_INTERVAL`] events, so a seek
//! copies one checkpoint and replays at most that many events.
//!
//! # Ordering
//!
//! Events are ordered by tick, then by track, then by their order in the track. Within one track the
//! file's own order is kept, so a note-off LilyPond writes before a note-on at the same tick stays
//! before it.

use std::sync::Arc;

use crate::smf::{
    self, ChannelKind, ChannelMessage, EventKind, Limits, MidiFile, SmfError, SmfFormat,
};
use crate::tempo::{BarBeat, MeterMap, TempoMap};

/// Events between two [`ChaseState`] checkpoints.
pub const CHECKPOINT_INTERVAL: usize = 4096;

/// The most tracks a timeline addresses individually for mute and solo; [`Limits::DEFAULT`] reads no
/// more than this.
pub const MAX_TRACKS: usize = 256;

/// A channel event at its absolute position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedEvent {
    /// Microseconds from the start at the file's own tempo.
    pub micros: u64,
    /// Ticks from the start.
    pub tick: u64,
    /// The index of the track the event came from.
    pub track: u16,
    /// The message.
    pub message: ChannelMessage,
}

/// What a timeline knows about one track.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct TrackInfo {
    /// The track's index in the file.
    pub index: u16,
    /// Its name meta event.
    pub name: Option<String>,
    /// Its instrument name meta event.
    pub instrument: Option<String>,
    /// The channels its events use, as a bit set: bit `n` is channel `n`.
    pub channels: u16,
    /// How many notes it strikes.
    pub notes: usize,
}

impl TrackInfo {
    /// Whether the track strikes any note — a conductor track does not.
    #[must_use]
    pub fn is_audible(&self) -> bool {
        self.notes > 0
    }
}

/// The state of one channel: what a seek must restore before the next event is meaningful.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelState {
    /// The last program change.
    pub program: Option<u8>,
    /// The last value of each controller; meaningful where `controllers_set` has the bit.
    pub controllers: [u8; 128],
    /// Which controllers have been set: bit `n` is controller `n`.
    pub controllers_set: u128,
    /// The last pitch-bend value.
    pub pitch_bend: Option<u16>,
    /// The pitch-bend range registered parameter 0 last set, `(semitones, cents)`. A seek restores
    /// it as a whole parameter write, because replaying its controllers one by one, in numeric
    /// order, would enter the data before selecting the parameter.
    pub bend_range: Option<(u8, u8)>,
    /// Whether the last parameter selected was a registered one (controllers 101 and 100) rather
    /// than a non-registered one (99 and 98).
    pub registered: bool,
    /// The last channel pressure.
    pub pressure: Option<u8>,
}

impl ChannelState {
    const EMPTY: Self = Self {
        program: None,
        controllers: [0; 128],
        controllers_set: 0,
        pitch_bend: None,
        bend_range: None,
        registered: false,
        pressure: None,
    };

    /// Whether registered parameter 0, the pitch-bend range, is the one a data entry addresses.
    fn addresses_bend_range(&self) -> bool {
        let selected = |controller: usize| {
            self.controllers_set & (1 << controller) != 0 && self.controllers[controller] == 0
        };
        self.registered && selected(101) && selected(100)
    }
}

/// A note that is sounding at a checkpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeldNote {
    /// How many note-ons on this channel and key are not yet released.
    pub count: u8,
    /// The velocity of the latest of them.
    pub velocity: u8,
    /// The track that struck the latest of them.
    pub track: u16,
}

/// Everything in force at one moment: each channel's state and the notes still held.
///
/// About 10 KiB; a backend keeps one preallocated and replays into it, never allocating on seek.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChaseState {
    /// Per channel.
    pub channels: [ChannelState; 16],
    /// Per channel, per key.
    pub held: [[HeldNote; 128]; 16],
}

impl Default for ChaseState {
    fn default() -> Self {
        Self {
            channels: [ChannelState::EMPTY; 16],
            held: [[HeldNote::default(); 128]; 16],
        }
    }
}

impl ChaseState {
    /// Account for `event` having played.
    pub fn apply(&mut self, event: &TimedEvent) {
        let channel = usize::from(event.message.channel & 0x0F);
        let state = &mut self.channels[channel];
        match event.message.kind {
            ChannelKind::NoteOn { key, velocity } => {
                let held = &mut self.held[channel][usize::from(key & 0x7F)];
                held.count = held.count.saturating_add(1);
                held.velocity = velocity;
                held.track = event.track;
            }
            ChannelKind::NoteOff { key, .. } => {
                let held = &mut self.held[channel][usize::from(key & 0x7F)];
                held.count = held.count.saturating_sub(1);
            }
            ChannelKind::Controller { controller, value } => {
                let controller = usize::from(controller & 0x7F);
                // Channel-mode messages (120–127) are commands, not state to restore.
                if controller < 120 {
                    match controller {
                        100 | 101 => state.registered = true,
                        98 | 99 => state.registered = false,
                        6 if state.addresses_bend_range() => {
                            state.bend_range = Some((value, state.bend_range.map_or(0, |r| r.1)));
                        }
                        38 if state.addresses_bend_range() => {
                            state.bend_range = Some((state.bend_range.map_or(2, |r| r.0), value));
                        }
                        _ => {}
                    }
                    state.controllers[controller] = value;
                    state.controllers_set |= 1 << controller;
                } else if controller == 121 {
                    state.controllers_set = 0;
                    state.pitch_bend = None;
                    state.pressure = None;
                } else if controller == 123 || controller == 120 {
                    for held in &mut self.held[channel] {
                        held.count = 0;
                    }
                }
            }
            ChannelKind::Program { program } => state.program = Some(program),
            ChannelKind::PitchBend { value } => state.pitch_bend = Some(value),
            ChannelKind::ChannelPressure { value } => state.pressure = Some(value),
            ChannelKind::KeyPressure { .. } => {}
        }
    }
}

/// A position on a timeline, in every unit the transport displays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct TimelinePosition {
    /// Microseconds from the start at the file's tempo.
    pub micros: u64,
    /// Ticks from the start.
    pub tick: u64,
    /// Bars and beats.
    pub bar_beat: BarBeat,
    /// Microseconds per quarter note in force.
    pub micros_per_quarter: u32,
}

/// A decoded file ready to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiTimeline {
    format: SmfFormat,
    tempo: TempoMap,
    meter: MeterMap,
    events: Vec<TimedEvent>,
    checkpoints: Vec<ChaseState>,
    tracks: Vec<TrackInfo>,
    end_tick: u64,
    duration_micros: u64,
    skipped_events: usize,
}

impl MidiTimeline {
    /// Read and build a timeline from a file's bytes.
    ///
    /// # Errors
    ///
    /// Whatever [`smf::read`] reports.
    pub fn from_bytes(bytes: &[u8], limits: Limits) -> Result<Arc<Self>, SmfError> {
        Ok(Arc::new(Self::from_file(&smf::read(bytes, limits)?)))
    }

    /// Build a timeline from a decoded file.
    #[must_use]
    pub fn from_file(file: &MidiFile) -> Self {
        let mut tempo_changes = Vec::new();
        let mut meter_changes = Vec::new();
        let mut tracks = Vec::with_capacity(file.tracks.len());
        let mut events = Vec::new();
        let mut end_tick = 0;

        for (index, track) in file.tracks.iter().enumerate().take(MAX_TRACKS) {
            let index = u16::try_from(index).unwrap_or(u16::MAX);
            let mut info = TrackInfo {
                index,
                name: track.name.clone(),
                instrument: track.instrument.clone(),
                channels: 0,
                notes: 0,
            };
            end_tick = end_tick.max(track.end_tick);
            for event in &track.events {
                match event.kind {
                    EventKind::Tempo { micros_per_quarter } => {
                        tempo_changes.push((event.tick, micros_per_quarter));
                    }
                    EventKind::TimeSignature {
                        numerator,
                        denominator_power,
                    } => meter_changes.push((event.tick, numerator, denominator_power)),
                    EventKind::Channel(message) => {
                        info.channels |= 1 << (message.channel & 0x0F);
                        if matches!(message.kind, ChannelKind::NoteOn { .. }) {
                            info.notes += 1;
                        }
                        events.push(TimedEvent {
                            micros: 0,
                            tick: event.tick,
                            track: index,
                            message,
                        });
                    }
                }
            }
            tracks.push(info);
        }

        // Stable: within one tick, track order and then file order survive.
        events.sort_by_key(|event| (event.tick, event.track));
        let tempo = TempoMap::new(file.ppq, tempo_changes);
        for event in &mut events {
            event.micros = tempo.micros_at(event.tick);
        }
        let mut checkpoints = Vec::with_capacity(events.len() / CHECKPOINT_INTERVAL + 1);
        let mut state = ChaseState::default();
        for (position, event) in events.iter().enumerate() {
            if position % CHECKPOINT_INTERVAL == 0 {
                checkpoints.push(state.clone());
            }
            state.apply(event);
        }
        if checkpoints.is_empty() {
            checkpoints.push(state);
        }

        let duration_micros = tempo.micros_at(end_tick);
        Self {
            format: file.format,
            meter: MeterMap::new(file.ppq, meter_changes),
            tempo,
            events,
            checkpoints,
            tracks,
            end_tick,
            duration_micros,
            skipped_events: file.skipped_events,
        }
    }

    /// Format 0 or 1.
    #[must_use]
    pub fn format(&self) -> SmfFormat {
        self.format
    }

    /// Ticks per quarter note.
    #[must_use]
    pub fn ppq(&self) -> u16 {
        self.tempo.ppq()
    }

    /// The tempo map.
    #[must_use]
    pub fn tempo(&self) -> &TempoMap {
        &self.tempo
    }

    /// The meter map.
    #[must_use]
    pub fn meter(&self) -> &MeterMap {
        &self.meter
    }

    /// Every channel event, in play order.
    #[must_use]
    pub fn events(&self) -> &[TimedEvent] {
        &self.events
    }

    /// The tracks, in file order.
    #[must_use]
    pub fn tracks(&self) -> &[TrackInfo] {
        &self.tracks
    }

    /// The last tick of the longest track.
    #[must_use]
    pub fn end_tick(&self) -> u64 {
        self.end_tick
    }

    /// The duration at the file's own tempo.
    #[must_use]
    pub fn duration_micros(&self) -> u64 {
        self.duration_micros
    }

    /// Meta and system-exclusive events that were read and not kept.
    #[must_use]
    pub fn skipped_events(&self) -> usize {
        self.skipped_events
    }

    /// The index of the first event at or after `micros`.
    #[must_use]
    pub fn index_at(&self, micros: u64) -> usize {
        self.events.partition_point(|event| event.micros < micros)
    }

    /// The position `micros` falls at.
    #[must_use]
    pub fn position(&self, micros: u64) -> TimelinePosition {
        let micros = micros.min(self.duration_micros);
        let tick = self.tempo.tick_at(micros);
        TimelinePosition {
            micros,
            tick,
            bar_beat: self.meter.bar_beat(tick),
            micros_per_quarter: self.tempo.micros_per_quarter_at(tick),
        }
    }

    /// Fill `state` with everything in force just before the event at `index`, copying one
    /// checkpoint and replaying at most [`CHECKPOINT_INTERVAL`] events. Allocation-free.
    pub fn chase_into(&self, index: usize, state: &mut ChaseState) {
        let index = index.min(self.events.len());
        let checkpoint = (index / CHECKPOINT_INTERVAL).min(self.checkpoints.len() - 1);
        state.clone_from(&self.checkpoints[checkpoint]);
        for event in &self.events[checkpoint * CHECKPOINT_INTERVAL..index] {
            state.apply(event);
        }
    }
}

#[cfg(test)]
mod tests;
