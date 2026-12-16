// SPDX-License-Identifier: MIT OR Apache-2.0

//! The real-time side for a synthesizer backend: the audio callback is the clock.
//!
//! [`Engine::render`] is what an audio callback calls with the device's buffer. At the start of every
//! block the [`Sequencer`] applies whatever the transport requested; then the playhead advances by
//! exactly the block's length, and every event inside the block reaches the synthesizer **at its own
//! frame offset** — the block is rendered in pieces split at each event. Timing is therefore
//! sample-accurate with respect to the audio device, whatever the operating system does to the
//! thread between callbacks.
//!
//! Nothing on the render path allocates, locks, logs or performs I/O. The tests hold the engine to
//! this with a counting allocator.
//!
//! # Level
//!
//! Both voices render at a conservative level — a solo line measured about −32 dBFS RMS with peaks
//! near −20 dBFS, whether the proofreading voice or a General MIDI SoundFont played it — so that a
//! full orchestra summed on one bus does not clip. The engine therefore raises every block by
//! [`REFERENCE_GAIN_DB`] plus the requested volume, and a peak limiter holds the result under
//! [`LIMIT`]: a solo line is heard at a useful level, and a tutti is compressed rather than clipped.
//! A volume change is ramped across one block, so it never clicks.

use crate::scheduler::{Output, Sequencer};

/// The gain every block is raised by before the requested volume, in decibels. See the module
/// documentation for the measurement it answers.
pub const REFERENCE_GAIN_DB: f32 = 12.0;
/// The level the limiter holds every sample under: −1 dBFS.
pub const LIMIT: f32 = 0.891;
/// How long the limiter takes to let go after a peak, as a time constant in seconds.
const RELEASE_SECONDS: f32 = 0.15;

/// Gain, then a peak limiter, applied to each rendered block in place.
#[derive(Debug, Clone, Copy)]
struct OutputStage {
    /// The linear gain applied to the last sample of the previous block.
    gain: f32,
    /// The limiter's peak envelope: never below the current sample's peak.
    envelope: f32,
    /// The envelope's per-sample decay factor.
    release: f32,
}

impl OutputStage {
    fn new(sample_rate: u32) -> Self {
        #[allow(
            clippy::cast_precision_loss,
            reason = "a sample rate is far below 2^24"
        )]
        let rate = sample_rate.max(1) as f32;
        Self {
            gain: gain_for(0),
            envelope: 0.0,
            release: (-1.0 / (RELEASE_SECONDS * rate)).exp(),
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32], volume_db: i32) {
        let frames = left.len().min(right.len());
        if frames == 0 {
            return;
        }
        let target = gain_for(volume_db);
        #[allow(
            clippy::cast_precision_loss,
            reason = "a block is at most a few thousand frames"
        )]
        let step = (target - self.gain) / frames as f32;
        for (l, r) in left[..frames].iter_mut().zip(&mut right[..frames]) {
            self.gain += step;
            let (raised_l, raised_r) = (*l * self.gain, *r * self.gain);
            let peak = raised_l.abs().max(raised_r.abs());
            if !peak.is_finite() {
                *l = 0.0;
                *r = 0.0;
                continue;
            }
            // Instant attack, exponential release: the envelope is at least this sample's peak,
            // so scaling by LIMIT / envelope can never overshoot LIMIT.
            self.envelope = if peak > self.envelope {
                peak
            } else {
                self.envelope * self.release + peak * (1.0 - self.release)
            };
            let reduction = if self.envelope > LIMIT {
                LIMIT / self.envelope
            } else {
                1.0
            };
            *l = raised_l * reduction;
            *r = raised_r * reduction;
        }
        self.gain = target;
    }
}

/// The linear gain for a requested volume, the reference gain included.
fn gain_for(volume_db: i32) -> f32 {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a volume is a few tens of decibels"
    )]
    let db = volume_db as f32 + REFERENCE_GAIN_DB;
    10.0_f32.powf(db / 20.0)
}

/// Something that turns channel messages into stereo audio. Every method is called from the audio
/// thread and must not allocate, block or perform I/O.
pub trait Synth: Output + Send + 'static {
    /// Render the next `left.len()` frames. `left` and `right` have the same length.
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);
}

/// The synthesizer backend's real-time state. See the module documentation.
#[derive(Debug)]
pub struct Engine<S> {
    sequencer: Sequencer,
    synth: S,
    sample_rate: u32,
    output: OutputStage,
}

impl<S: Synth> Engine<S> {
    /// An engine playing `sequencer` through `synth` at `sample_rate`.
    #[must_use]
    pub fn new(sequencer: Sequencer, synth: S, sample_rate: u32) -> Self {
        Self {
            sequencer,
            synth,
            sample_rate: sample_rate.max(1),
            output: OutputStage::new(sample_rate),
        }
    }

    /// The sequencer.
    #[must_use]
    pub fn sequencer(&self) -> &Sequencer {
        &self.sequencer
    }

    /// The synthesizer.
    #[must_use]
    pub fn synth(&self) -> &S {
        &self.synth
    }

    #[cfg(test)]
    fn synth_mut(&mut self) -> &mut S {
        &mut self.synth
    }

    /// The sample rate the engine renders at.
    #[must_use]
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Render one block into `left` and `right`; the shorter length is used.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        self.sequencer.apply_requests(&mut self.synth);

        let start = self.sequencer.micros();
        let end = self
            .sequencer
            .advance_frames(frames as u64, self.sample_rate);
        let span = u128::from(end.saturating_sub(start).max(1));
        let mut rendered = 0usize;
        while let Some((event, audible)) = self.sequencer.pop_due(end) {
            let offset = usize::try_from(
                u128::from(event.micros.saturating_sub(start)) * frames as u128 / span,
            )
            .unwrap_or(frames)
            .min(frames);
            if offset > rendered {
                self.synth
                    .render(&mut left[rendered..offset], &mut right[rendered..offset]);
                rendered = offset;
            }
            if audible {
                self.synth.message(event.message);
            }
        }
        if rendered < frames {
            self.synth
                .render(&mut left[rendered..], &mut right[rendered..]);
        }
        self.sequencer.finish(&mut self.synth);
        let volume = self.sequencer.control().volume_db();
        self.output.process(left, right, volume);
    }
}

#[cfg(test)]
mod tests;
