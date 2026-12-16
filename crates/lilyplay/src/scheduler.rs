// SPDX-License-Identifier: MIT OR Apache-2.0

//! The backend-neutral transport: one [`Sequencer`], driven by whichever clock a backend has.
//!
//! A backend owns a [`Sequencer`] on its real-time side and calls it in a loop:
//!
//! 1. [`Sequencer::apply_requests`] — converge on what [`Control`] asks for;
//! 2. [`Sequencer::advance_frames`] or [`Sequencer::advance_wall`] — move the playhead by the
//!    backend's own measure of elapsed time, scaled by the requested speed;
//! 3. [`Sequencer::pop_due`] until it returns `None` — every event before the new position;
//! 4. [`Sequencer::finish`] — detect the end and publish the position.
//!
//! The synthesizer backend's clock is the audio device ([`crate::engine::Engine`]); a MIDI port's is
//! the monotonic clock ([`PortScheduler`]). Tests drive both with virtual time, so every timing
//! claim is checked deterministically.
//!
//! # Seeking, pausing and resuming
//!
//! A seek silences the output, restores each channel's program, controllers, pitch bend and
//! pressure as they stand at the target, and strikes again every note held across it — so a seek
//! into the middle of a long chord is heard as that chord. Resuming from a pause is the same
//! operation at the paused position. Pausing releases every note; stopping also returns to the
//! start. A playing transport that runs off the end holds there as [`TransportState::Ended`]; asked
//! to play again, it starts from the beginning.
//!
//! # Real-time rules
//!
//! After [`Sequencer::new`], nothing here allocates, locks, logs or performs I/O: the chase state
//! is preallocated, the timeline is shared and immutable, and requests arrive through atomics.

use std::sync::Arc;

use crate::control::{Control, TrackMask, TransportState};
use crate::smf::{ChannelKind, ChannelMessage};
use crate::timeline::{ChaseState, MidiTimeline, TimedEvent};

/// Where a sequencer's messages go. Called on the real-time side: no allocation, blocking or I/O
/// beyond handing the message to the device.
pub trait Output {
    /// Deliver one channel message now.
    fn message(&mut self, message: ChannelMessage);
    /// Release every sounding note, letting it decay naturally.
    fn release_all(&mut self);
    /// Silence everything immediately and return every channel to its initial state.
    fn reset(&mut self);
}

/// An exact position that advances by frames or by wall-clock time at a speed.
///
/// The fractional part of every advance is carried rather than discarded, so a playhead advanced a
/// million times by one 512-frame block at 44.1 kHz lands exactly where one advance by the total
/// would.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Playhead {
    micros: u64,
    /// Remainder of the last division.
    carry: u128,
}

impl Playhead {
    /// A playhead at `micros`.
    #[must_use]
    pub fn at(micros: u64) -> Self {
        Self { micros, carry: 0 }
    }

    /// Where it is.
    #[must_use]
    pub fn micros(&self) -> u64 {
        self.micros
    }

    /// Advance by `frames` at `sample_rate` and `speed_percent`, returning the new position.
    pub fn advance_frames(&mut self, frames: u64, sample_rate: u32, speed_percent: u32) -> u64 {
        let denominator = 100 * u128::from(sample_rate.max(1));
        let numerator = u128::from(frames) * 1_000_000 * u128::from(speed_percent) + self.carry;
        self.micros = self
            .micros
            .saturating_add(u64::try_from(numerator / denominator).unwrap_or(u64::MAX));
        self.carry = numerator % denominator;
        self.micros
    }

    /// Advance by `wall_micros` of real time at `speed_percent`, returning the new position.
    pub fn advance_wall(&mut self, wall_micros: u64, speed_percent: u32) -> u64 {
        let numerator = u128::from(wall_micros) * u128::from(speed_percent) + self.carry;
        self.micros = self
            .micros
            .saturating_add(u64::try_from(numerator / 100).unwrap_or(u64::MAX));
        self.carry = numerator % 100;
        self.micros
    }
}

/// The transport's real-time state. See the module documentation.
pub struct Sequencer {
    timeline: Arc<MidiTimeline>,
    control: Arc<Control>,
    playhead: Playhead,
    next: usize,
    state: TransportState,
    audible: TrackMask,
    seen_seek: u64,
    seen_audible: u64,
    /// What has been played so far, audible or not: the source of truth for held notes.
    live: Box<ChaseState>,
    /// Scratch space for a seek.
    chase: Box<ChaseState>,
}

impl std::fmt::Debug for Sequencer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sequencer")
            .field("playhead", &self.playhead)
            .field("next", &self.next)
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

impl Sequencer {
    /// A sequencer for `timeline`, obeying `control`. Allocates; call it before real-time use.
    #[must_use]
    pub fn new(timeline: Arc<MidiTimeline>, control: Arc<Control>) -> Self {
        let (_, seen_seek) = control.seek_request();
        let (audible, seen_audible) = control.audible_request();
        Self {
            timeline,
            control,
            playhead: Playhead::default(),
            next: 0,
            state: TransportState::Stopped,
            audible,
            seen_seek,
            seen_audible,
            live: Box::default(),
            chase: Box::default(),
        }
    }

    /// The timeline being played.
    #[must_use]
    pub fn timeline(&self) -> &Arc<MidiTimeline> {
        &self.timeline
    }

    /// The control block this sequencer obeys.
    #[must_use]
    pub fn control(&self) -> &Arc<Control> {
        &self.control
    }

    /// Where the transport is.
    #[must_use]
    pub fn state(&self) -> TransportState {
        self.state
    }

    /// The playhead's position.
    #[must_use]
    pub fn micros(&self) -> u64 {
        self.playhead.micros()
    }

    /// The position of the next event to play, if any is left.
    #[must_use]
    pub fn next_event_micros(&self) -> Option<u64> {
        self.timeline
            .events()
            .get(self.next)
            .map(|event| event.micros)
    }

    /// Converge on what the control block requests, sending `output` whatever that takes.
    pub fn apply_requests(&mut self, output: &mut impl Output) {
        let (audible, audible_generation) = self.control.audible_request();
        if audible_generation != self.seen_audible {
            self.seen_audible = audible_generation;
            self.set_audible(audible, output);
        }

        let (seek, seek_generation) = self.control.seek_request();
        let seek_requested = seek_generation != self.seen_seek;
        if seek_requested {
            self.seen_seek = seek_generation;
        }
        let duration = self.timeline.duration_micros();

        match (self.control.requested_state(), self.state) {
            // A stopped transport is at the start by definition; one that wants to be positioned
            // asks to be paused first (`crate::session`).
            (TransportState::Stopped, TransportState::Stopped) => {}
            (TransportState::Stopped, _) => {
                output.reset();
                self.playhead = Playhead::default();
                self.next = 0;
                *self.live = ChaseState::default();
                self.state = TransportState::Stopped;
            }
            (TransportState::Playing, TransportState::Playing) => {
                if seek_requested {
                    self.seek(seek, output);
                }
            }
            (TransportState::Playing, current) => {
                let from = if seek_requested {
                    seek
                } else if current == TransportState::Ended {
                    0
                } else {
                    self.playhead.micros()
                };
                self.seek(from, output);
                self.state = TransportState::Playing;
            }
            (_, TransportState::Playing) => {
                output.release_all();
                self.state = TransportState::Paused;
                if seek_requested {
                    self.playhead = Playhead::at(seek.min(duration));
                }
            }
            (_, current) => {
                if seek_requested {
                    self.playhead = Playhead::at(seek.min(duration));
                    self.state = TransportState::Paused;
                } else if current == TransportState::Stopped {
                    self.state = TransportState::Paused;
                }
            }
        }
    }

    /// While playing, advance by `frames` of audio at `sample_rate`; returns the new position.
    pub fn advance_frames(&mut self, frames: u64, sample_rate: u32) -> u64 {
        if self.state == TransportState::Playing {
            self.playhead
                .advance_frames(frames, sample_rate, self.control.speed_percent());
        }
        self.playhead.micros()
    }

    /// While playing, advance by `wall_micros` of real time; returns the new position.
    pub fn advance_wall(&mut self, wall_micros: u64) -> u64 {
        if self.state == TransportState::Playing {
            self.playhead
                .advance_wall(wall_micros, self.control.speed_percent());
        }
        self.playhead.micros()
    }

    /// The next event before `until`, already accounted for, and whether its track is audible —
    /// or `None` once there is none. Only a playing transport yields events.
    pub fn pop_due(&mut self, until: u64) -> Option<(TimedEvent, bool)> {
        if self.state != TransportState::Playing {
            return None;
        }
        let event = *self.timeline.events().get(self.next)?;
        if event.micros >= until {
            return None;
        }
        self.next += 1;
        self.live.apply(&event);
        Some((event, self.audible.contains(event.track)))
    }

    /// Detect the end of the timeline and publish where the transport is.
    pub fn finish(&mut self, output: &mut impl Output) {
        let duration = self.timeline.duration_micros();
        if self.state == TransportState::Playing
            && self.next >= self.timeline.events().len()
            && self.playhead.micros() >= duration
        {
            self.playhead = Playhead::at(duration);
            output.release_all();
            self.state = TransportState::Ended;
            self.control.end_reached();
        }
        self.control
            .publish(self.state, self.playhead.micros(), self.seen_seek);
    }

    /// Jump to `micros` and make `output` sound as it would had it played up to there.
    fn seek(&mut self, micros: u64, output: &mut impl Output) {
        let micros = micros.min(self.timeline.duration_micros());
        output.reset();
        self.next = self.timeline.index_at(micros);
        self.timeline.chase_into(self.next, &mut self.chase);
        for channel in 0..16u8 {
            let state = self.chase.channels[usize::from(channel)];
            if let Some(program) = state.program {
                output.message(ChannelMessage {
                    channel,
                    kind: ChannelKind::Program { program },
                });
            }
            // Data entry (6 and 38) is a write to whichever parameter is selected, not state of its
            // own: the one parameter it sets that playback needs, the bend range, is restored below
            // as a whole write, and the selection after it.
            let mut set = state.controllers_set & !(1 << 6 | 1 << 38);
            while set != 0 {
                let controller = u8::try_from(set.trailing_zeros()).unwrap_or(0);
                set &= set - 1;
                output.message(ChannelMessage {
                    channel,
                    kind: ChannelKind::Controller {
                        controller,
                        value: state.controllers[usize::from(controller)],
                    },
                });
            }
            if let Some((semitones, cents)) = state.bend_range {
                let selected = |controller: usize| {
                    if state.controllers_set & (1 << controller) != 0 {
                        state.controllers[controller]
                    } else {
                        127
                    }
                };
                for (controller, value) in [
                    (101, 0),
                    (100, 0),
                    (6, semitones),
                    (38, cents),
                    (101, selected(101)),
                    (100, selected(100)),
                ] {
                    output.message(ChannelMessage {
                        channel,
                        kind: ChannelKind::Controller { controller, value },
                    });
                }
            }
            if let Some(value) = state.pitch_bend {
                output.message(ChannelMessage {
                    channel,
                    kind: ChannelKind::PitchBend { value },
                });
            }
            if let Some(value) = state.pressure {
                output.message(ChannelMessage {
                    channel,
                    kind: ChannelKind::ChannelPressure { value },
                });
            }
            for key in 0..128u8 {
                let held = self.chase.held[usize::from(channel)][usize::from(key)];
                if held.count > 0 && self.audible.contains(held.track) {
                    output.message(ChannelMessage {
                        channel,
                        kind: ChannelKind::NoteOn {
                            key,
                            velocity: held.velocity,
                        },
                    });
                }
            }
        }
        self.live.clone_from(&self.chase);
        self.playhead = Playhead::at(micros);
    }

    /// Change which tracks sound, releasing the notes of any track that just fell silent.
    fn set_audible(&mut self, audible: TrackMask, output: &mut impl Output) {
        for channel in 0..16u8 {
            for key in 0..128u8 {
                let held = self.live.held[usize::from(channel)][usize::from(key)];
                if held.count > 0
                    && self.audible.contains(held.track)
                    && !audible.contains(held.track)
                {
                    output.message(ChannelMessage {
                        channel,
                        kind: ChannelKind::NoteOff { key, velocity: 64 },
                    });
                }
            }
        }
        self.audible = audible;
    }
}

/// How long a port driver may sleep while nothing is due, so a request is seen promptly.
pub const IDLE_WAKE_MICROS: u64 = 5_000;

/// The real-time side for a MIDI-port backend: the monotonic clock is the clock.
///
/// [`PortScheduler::poll`] takes the current time, plays everything due, and says when it next
/// needs to run. The native driver sleeps until then, wakes early on a request, and calls it
/// again; tests call it with virtual time.
#[derive(Debug)]
pub struct PortScheduler {
    sequencer: Sequencer,
    last_wall: Option<u64>,
}

impl PortScheduler {
    /// A scheduler for `sequencer`.
    #[must_use]
    pub fn new(sequencer: Sequencer) -> Self {
        Self {
            sequencer,
            last_wall: None,
        }
    }

    /// The sequencer.
    #[must_use]
    pub fn sequencer(&self) -> &Sequencer {
        &self.sequencer
    }

    /// Play everything due at `now_wall_micros` and return the wall-clock time of the next wake-up.
    pub fn poll(&mut self, now_wall_micros: u64, output: &mut impl Output) -> u64 {
        let elapsed = self
            .last_wall
            .map_or(0, |last| now_wall_micros.saturating_sub(last));
        self.last_wall = Some(now_wall_micros);

        let was_playing = self.sequencer.state() == TransportState::Playing;
        self.sequencer.apply_requests(output);
        // Time that passed before this call only counts if the transport was already playing: a
        // play request starts the clock now, not at the previous wake-up.
        let position = if was_playing && self.sequencer.state() == TransportState::Playing {
            self.sequencer.advance_wall(elapsed)
        } else {
            self.sequencer.micros()
        };
        while let Some((event, audible)) = self.sequencer.pop_due(position.saturating_add(1)) {
            if audible {
                output.message(event.message);
            }
        }
        self.sequencer.finish(output);

        if self.sequencer.state() != TransportState::Playing {
            return now_wall_micros + IDLE_WAKE_MICROS;
        }
        let Some(next) = self.sequencer.next_event_micros() else {
            return now_wall_micros + IDLE_WAKE_MICROS;
        };
        let media_until = next.saturating_sub(position);
        let speed = u64::from(self.sequencer.control().speed_percent().max(1));
        let wall_until = media_until.saturating_mul(100).div_ceil(speed);
        now_wall_micros + wall_until.min(IDLE_WAKE_MICROS)
    }
}

#[cfg(test)]
mod tests;
