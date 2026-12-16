// SPDX-License-Identifier: MIT OR Apache-2.0

//! The lock-free meeting point between the transport and a backend's real-time side.
//!
//! The transport — a bridge handler, the CLI — *requests*: a state, a seek, a speed, which tracks are
//! audible. The real-time side — an audio callback or a MIDI-port thread — *observes* each request
//! at the start of its next block or wake-up and *publishes* where it is. Every field is an atomic,
//! so neither side ever waits for the other: the audio callback never blocks on a lock a UI thread
//! holds, and a UI thread never blocks on a callback that the operating system has stopped calling.
//!
//! A request that must be seen exactly once — a seek, a new audibility mask — carries a generation
//! counter the real-time side compares with the last one it applied. A state request is a level,
//! not an edge: the real-time side converges on it.

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicU8, Ordering};

use crate::timeline::MAX_TRACKS;

/// The slowest proofreading speed, in percent.
pub const MIN_SPEED_PERCENT: u32 = 25;
/// The fastest proofreading speed, in percent.
pub const MAX_SPEED_PERCENT: u32 = 200;
/// The quietest output volume, in decibels relative to the synthesizer's reference level.
pub const MIN_VOLUME_DB: i32 = -30;
/// The loudest output volume, in decibels relative to the synthesizer's reference level.
pub const MAX_VOLUME_DB: i32 = 12;

/// Where a transport is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum TransportState {
    /// At the start, silent.
    Stopped,
    /// Advancing.
    Playing,
    /// Held at a position, silent.
    Paused,
    /// Reached the end of the timeline and held there.
    Ended,
}

impl TransportState {
    const fn to_u8(self) -> u8 {
        match self {
            Self::Stopped => 0,
            Self::Playing => 1,
            Self::Paused => 2,
            Self::Ended => 3,
        }
    }

    const fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::Playing,
            2 => Self::Paused,
            3 => Self::Ended,
            _ => Self::Stopped,
        }
    }
}

/// A set of tracks, by index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TrackMask([u64; MAX_TRACKS / 64]);

impl TrackMask {
    /// Every track.
    pub const ALL: Self = Self([u64::MAX; MAX_TRACKS / 64]);
    /// No track.
    pub const NONE: Self = Self([0; MAX_TRACKS / 64]);

    /// Whether `track` is in the set. A track beyond [`MAX_TRACKS`] never is.
    #[must_use]
    pub fn contains(&self, track: u16) -> bool {
        let track = usize::from(track);
        track < MAX_TRACKS && self.0[track / 64] & (1 << (track % 64)) != 0
    }

    /// Add or remove `track`.
    pub fn set(&mut self, track: u16, member: bool) {
        let track = usize::from(track);
        if track >= MAX_TRACKS {
            return;
        }
        if member {
            self.0[track / 64] |= 1 << (track % 64);
        } else {
            self.0[track / 64] &= !(1 << (track % 64));
        }
    }

    /// Whether the set is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// The tracks that sound given `muted` and `soloed`: the soloed tracks when any are, otherwise
    /// every track that is not muted. A track both soloed and muted is silent.
    #[must_use]
    pub fn audible(muted: &Self, soloed: &Self) -> Self {
        let mut words = [0u64; MAX_TRACKS / 64];
        for (index, word) in words.iter_mut().enumerate() {
            let base = if soloed.is_empty() {
                u64::MAX
            } else {
                soloed.0[index]
            };
            *word = base & !muted.0[index];
        }
        Self(words)
    }
}

/// What the real-time side has observed going wrong. Published, never reset by that side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Faults {
    /// The output device reported an error and the stream is gone.
    pub device_lost: bool,
    /// Blocks or wake-ups that ran later than their deadline.
    pub late_blocks: u64,
}

/// The shared control block. See the module documentation.
#[derive(Debug)]
pub struct Control {
    requested: AtomicU8,
    seek_micros: AtomicU64,
    seek_generation: AtomicU64,
    speed_percent: AtomicU32,
    volume_db: AtomicI32,
    audible: [AtomicU64; MAX_TRACKS / 64],
    audible_generation: AtomicU64,
    published_state: AtomicU8,
    position_micros: AtomicU64,
    /// The last seek generation the real-time side applied.
    applied_seek_generation: AtomicU64,
    device_lost: AtomicBool,
    late_blocks: AtomicU64,
}

impl Default for Control {
    fn default() -> Self {
        Self::new()
    }
}

impl Control {
    /// A control block at the start: stopped, full speed, every track audible.
    #[must_use]
    pub fn new() -> Self {
        Self {
            requested: AtomicU8::new(TransportState::Stopped.to_u8()),
            seek_micros: AtomicU64::new(0),
            seek_generation: AtomicU64::new(0),
            speed_percent: AtomicU32::new(100),
            volume_db: AtomicI32::new(0),
            audible: [const { AtomicU64::new(u64::MAX) }; MAX_TRACKS / 64],
            audible_generation: AtomicU64::new(0),
            published_state: AtomicU8::new(TransportState::Stopped.to_u8()),
            position_micros: AtomicU64::new(0),
            applied_seek_generation: AtomicU64::new(0),
            device_lost: AtomicBool::new(false),
            late_blocks: AtomicU64::new(0),
        }
    }

    // ---- requests, from the transport ------------------------------------------------------

    /// Ask for `state`. [`TransportState::Ended`] is not requestable and is ignored.
    pub fn request_state(&self, state: TransportState) {
        if state != TransportState::Ended {
            self.requested.store(state.to_u8(), Ordering::Release);
        }
    }

    /// Ask for a seek to `micros`.
    pub fn request_seek(&self, micros: u64) {
        self.seek_micros.store(micros, Ordering::Release);
        self.seek_generation.fetch_add(1, Ordering::AcqRel);
    }

    /// Ask for a playback speed, clamped to the proofreading range.
    pub fn request_speed(&self, percent: u32) {
        self.speed_percent.store(
            percent.clamp(MIN_SPEED_PERCENT, MAX_SPEED_PERCENT),
            Ordering::Release,
        );
    }

    /// Ask for an output volume, in decibels, clamped to [`MIN_VOLUME_DB`]–[`MAX_VOLUME_DB`]. Only
    /// the synthesizer backend renders audio, so only it applies this; a MIDI port ignores it.
    pub fn request_volume_db(&self, db: i32) {
        self.volume_db
            .store(db.clamp(MIN_VOLUME_DB, MAX_VOLUME_DB), Ordering::Release);
    }

    /// Ask for exactly `mask` to be audible.
    pub fn request_audible(&self, mask: TrackMask) {
        for (slot, word) in self.audible.iter().zip(mask.0) {
            slot.store(word, Ordering::Release);
        }
        self.audible_generation.fetch_add(1, Ordering::AcqRel);
    }

    // ---- observation, from the real-time side ----------------------------------------------

    /// The state last requested.
    #[must_use]
    pub fn requested_state(&self) -> TransportState {
        TransportState::from_u8(self.requested.load(Ordering::Acquire))
    }

    /// The requested seek and its generation.
    #[must_use]
    pub fn seek_request(&self) -> (u64, u64) {
        let generation = self.seek_generation.load(Ordering::Acquire);
        (self.seek_micros.load(Ordering::Acquire), generation)
    }

    /// The requested speed, in percent.
    #[must_use]
    pub fn speed_percent(&self) -> u32 {
        self.speed_percent.load(Ordering::Acquire)
    }

    /// The requested output volume, in decibels.
    #[must_use]
    pub fn volume_db(&self) -> i32 {
        self.volume_db.load(Ordering::Acquire)
    }

    /// The requested audibility mask and its generation.
    #[must_use]
    pub fn audible_request(&self) -> (TrackMask, u64) {
        let generation = self.audible_generation.load(Ordering::Acquire);
        let mut words = [0u64; MAX_TRACKS / 64];
        for (word, slot) in words.iter_mut().zip(&self.audible) {
            *word = slot.load(Ordering::Acquire);
        }
        (TrackMask(words), generation)
    }

    /// A playing transport that ran off the end asks itself to hold there. Only replaces a
    /// `Playing` request, so a stop or pause requested at the same instant wins.
    pub fn end_reached(&self) {
        let _ = self.requested.compare_exchange(
            TransportState::Playing.to_u8(),
            TransportState::Paused.to_u8(),
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Publish where the real-time side is, and the last seek generation it has applied.
    pub fn publish(&self, state: TransportState, micros: u64, seek_generation: u64) {
        self.published_state.store(state.to_u8(), Ordering::Release);
        self.position_micros.store(micros, Ordering::Release);
        self.applied_seek_generation
            .store(seek_generation, Ordering::Release);
    }

    /// Record that the output device is gone.
    pub fn report_device_lost(&self) {
        self.device_lost.store(true, Ordering::Release);
    }

    /// Record a block or wake-up that ran late.
    pub fn report_late_block(&self) {
        self.late_blocks.fetch_add(1, Ordering::AcqRel);
    }

    // ---- reading what was published ---------------------------------------------------------

    /// The state and position the real-time side last published — except that a seek it has not
    /// applied yet reports what applying it will produce: its target, and a stopped transport
    /// asked to be positioned as paused there. A transport is asked to seek dozens of times a
    /// second while a position slider is dragged; reporting the old position until the next audio
    /// block would pull the slider back under the pointer each time.
    #[must_use]
    pub fn published(&self) -> (TransportState, u64) {
        let state = TransportState::from_u8(self.published_state.load(Ordering::Acquire));
        let (target, requested) = self.seek_request();
        if self.applied_seek_generation.load(Ordering::Acquire) == requested {
            return (state, self.position_micros.load(Ordering::Acquire));
        }
        match (state, self.requested_state()) {
            // A seek while stopped *and still asked to stop* is ignored when it is applied.
            (TransportState::Stopped, TransportState::Stopped) => {
                (state, self.position_micros.load(Ordering::Acquire))
            }
            (TransportState::Stopped, _) => (TransportState::Paused, target),
            _ => (state, target),
        }
    }

    /// The faults observed so far.
    #[must_use]
    pub fn faults(&self) -> Faults {
        Faults {
            device_lost: self.device_lost.load(Ordering::Acquire),
            late_blocks: self.late_blocks.load(Ordering::Acquire),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solo_wins_over_everything_else_and_mute_wins_over_solo() {
        let mut muted = TrackMask::NONE;
        let mut soloed = TrackMask::NONE;
        assert!(TrackMask::audible(&muted, &soloed).contains(3));
        muted.set(3, true);
        assert!(!TrackMask::audible(&muted, &soloed).contains(3));
        assert!(TrackMask::audible(&muted, &soloed).contains(4));
        soloed.set(4, true);
        let audible = TrackMask::audible(&muted, &soloed);
        assert!(audible.contains(4));
        assert!(!audible.contains(5));
        soloed.set(3, true);
        assert!(!TrackMask::audible(&muted, &soloed).contains(3));
        assert!(!TrackMask::ALL.contains(300));
    }

    #[test]
    fn end_reached_does_not_override_a_concurrent_stop() {
        let control = Control::new();
        control.request_state(TransportState::Stopped);
        control.end_reached();
        assert_eq!(control.requested_state(), TransportState::Stopped);
        control.request_state(TransportState::Playing);
        control.end_reached();
        assert_eq!(control.requested_state(), TransportState::Paused);
    }

    #[test]
    fn speed_is_clamped_and_seeks_are_counted() {
        let control = Control::new();
        control.request_speed(1000);
        assert_eq!(control.speed_percent(), MAX_SPEED_PERCENT);
        control.request_speed(1);
        assert_eq!(control.speed_percent(), MIN_SPEED_PERCENT);
        let (_, before) = control.seek_request();
        control.request_seek(42);
        assert_eq!(control.seek_request(), (42, before + 1));
    }

    #[test]
    fn a_seek_not_yet_applied_is_published_as_its_target() {
        let control = Control::new();
        control.publish(TransportState::Playing, 1_000, 0);
        assert_eq!(control.published(), (TransportState::Playing, 1_000));
        control.request_seek(5_000);
        control.request_seek(7_000);
        assert_eq!(control.published(), (TransportState::Playing, 7_000));
        // The real-time side applied the latest request and has moved on from it.
        control.publish(TransportState::Playing, 7_300, control.seek_request().1);
        assert_eq!(control.published(), (TransportState::Playing, 7_300));

        // Positioning a stopped transport: paused at the target, as it will be once applied.
        let stopped = Control::new();
        stopped.request_state(TransportState::Paused);
        stopped.request_seek(9_000);
        assert_eq!(stopped.published(), (TransportState::Paused, 9_000));
        // A seek a stop overrides is not shown at all.
        stopped.request_state(TransportState::Stopped);
        assert_eq!(stopped.published(), (TransportState::Stopped, 0));
    }
}
