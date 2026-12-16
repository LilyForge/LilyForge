// SPDX-License-Identifier: MIT OR Apache-2.0

//! LilyForge's proofreading voice: a small synthesizer that needs no sound assets.
//!
//! It exists so that playback works on every machine with an audio device and nothing else — no
//! SoundFont, no network, nothing whose redistribution rights packaging would have to verify
//! (ADR-0012 §4). It is built for hearing **wrong notes, wrong rhythms and wrong entries**, not for
//! judging orchestration:
//!
//! - pitch follows the key and the channel's pitch bend, over the range registered parameter 0
//!   sets (±2 semitones until it is set) — which is how a glissando's slide sounds (`crate::slide`);
//! - General MIDI program families get distinguishable timbres — a handful of harmonics each, and a
//!   sustaining or decaying envelope — so two lines in different instruments separate by ear;
//! - velocity, channel volume (CC 7), expression (CC 11), pan (CC 10) and the sustain pedal (CC 64)
//!   are honoured, because dynamics and balance are part of what a proofreader listens for;
//! - channel 10 (index 9) plays a short pitched noise burst per key rather than a drum kit.
//!
//! # Real-time behaviour
//!
//! Every wavetable is computed in [`ProofreadingVoice::new`]. Rendering walks a fixed array of
//! [`MAX_VOICES`] voices with table lookups and linear interpolation: no allocation, no locks, no
//! trigonometry per sample. When every voice is busy, the quietest released voice, or failing that
//! the oldest, is taken.
//!
//! Each wavetable is band-limited for the note it plays: a note whose upper harmonics would pass the
//! Nyquist frequency uses a table with fewer of them, so high notes do not alias.

// Sample arithmetic converts between table indices, sample rates and `f32` constantly. Every value
// converted is exactly representable in an `f32` (indices below 2¹¹, sample rates below 2²⁰) or
// is a phase already confined to `0..TABLE_LEN` and non-negative, so the precision, truncation and
// sign lints describe losses that cannot occur here.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use crate::engine::Synth;
use crate::scheduler::Output;
use crate::smf::{ChannelKind, ChannelMessage};

/// Simultaneous voices.
pub const MAX_VOICES: usize = 64;

const TABLE_LEN: usize = 2048;
/// Harmonic limits of the band-limited table levels.
const LEVELS: [usize; 4] = [1, 2, 4, 8];
const PERCUSSION_CHANNEL: u8 = 9;
const MASTER_GAIN: f32 = 0.18;

/// A timbre family: harmonic amplitudes and an envelope.
#[derive(Debug, Clone, Copy)]
struct Family {
    harmonics: [f32; 8],
    attack_s: f32,
    /// Seconds for a held note to fall to `sustain`.
    decay_s: f32,
    sustain: f32,
    release_s: f32,
}

/// One family per eight General MIDI programs, in program order.
const FAMILIES: [Family; 16] = [
    // Piano
    family(
        [1.0, 0.45, 0.25, 0.12, 0.08, 0.05, 0.03, 0.02],
        0.002,
        1.8,
        0.0,
        0.25,
    ),
    // Chromatic percussion
    family(
        [1.0, 0.0, 0.35, 0.0, 0.15, 0.0, 0.05, 0.0],
        0.001,
        1.2,
        0.0,
        0.3,
    ),
    // Organ
    family(
        [1.0, 0.7, 0.5, 0.35, 0.2, 0.12, 0.08, 0.05],
        0.01,
        0.05,
        0.9,
        0.08,
    ),
    // Guitar
    family(
        [1.0, 0.6, 0.3, 0.2, 0.1, 0.06, 0.03, 0.02],
        0.002,
        1.4,
        0.0,
        0.2,
    ),
    // Bass
    family(
        [1.0, 0.5, 0.2, 0.08, 0.04, 0.02, 0.0, 0.0],
        0.004,
        1.6,
        0.1,
        0.15,
    ),
    // Strings
    family(
        [1.0, 0.55, 0.38, 0.27, 0.2, 0.15, 0.11, 0.08],
        0.06,
        0.2,
        0.85,
        0.2,
    ),
    // Ensemble
    family(
        [1.0, 0.5, 0.33, 0.25, 0.18, 0.12, 0.09, 0.06],
        0.08,
        0.2,
        0.85,
        0.3,
    ),
    // Brass
    family(
        [1.0, 0.8, 0.6, 0.45, 0.32, 0.22, 0.15, 0.1],
        0.04,
        0.15,
        0.8,
        0.12,
    ),
    // Reed
    family(
        [1.0, 0.1, 0.55, 0.08, 0.35, 0.05, 0.2, 0.03],
        0.03,
        0.1,
        0.85,
        0.1,
    ),
    // Pipe
    family(
        [1.0, 0.15, 0.06, 0.03, 0.0, 0.0, 0.0, 0.0],
        0.04,
        0.1,
        0.85,
        0.1,
    ),
    // Synth lead
    family(
        [1.0, 0.5, 0.33, 0.25, 0.2, 0.16, 0.14, 0.12],
        0.005,
        0.1,
        0.9,
        0.08,
    ),
    // Synth pad
    family(
        [1.0, 0.3, 0.15, 0.08, 0.05, 0.03, 0.02, 0.01],
        0.2,
        0.3,
        0.8,
        0.5,
    ),
    // Synth effects
    family(
        [1.0, 0.2, 0.3, 0.1, 0.1, 0.05, 0.05, 0.02],
        0.05,
        0.5,
        0.6,
        0.4,
    ),
    // Ethnic
    family(
        [1.0, 0.4, 0.3, 0.15, 0.1, 0.05, 0.03, 0.01],
        0.003,
        1.0,
        0.2,
        0.2,
    ),
    // Percussive
    family(
        [1.0, 0.0, 0.2, 0.0, 0.1, 0.0, 0.0, 0.0],
        0.001,
        0.4,
        0.0,
        0.1,
    ),
    // Sound effects
    family(
        [1.0, 0.3, 0.3, 0.3, 0.2, 0.2, 0.1, 0.1],
        0.01,
        0.5,
        0.4,
        0.3,
    ),
];

const fn family(
    harmonics: [f32; 8],
    attack_s: f32,
    decay_s: f32,
    sustain: f32,
    release_s: f32,
) -> Family {
    Family {
        harmonics,
        attack_s,
        decay_s,
        sustain,
        release_s,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Idle,
    Attack,
    Decay,
    Release,
}

#[derive(Debug, Clone, Copy)]
struct Voice {
    stage: Stage,
    channel: u8,
    key: u8,
    /// Released by a note-off while the sustain pedal was down.
    pedal_held: bool,
    family: usize,
    level: usize,
    percussion: bool,
    phase: f32,
    increment: f32,
    envelope: f32,
    velocity_gain: f32,
    age: u64,
    noise: u32,
    filtered: f32,
}

impl Voice {
    const IDLE: Self = Self {
        stage: Stage::Idle,
        channel: 0,
        key: 0,
        pedal_held: false,
        family: 0,
        level: 0,
        percussion: false,
        phase: 0.0,
        increment: 0.0,
        envelope: 0.0,
        velocity_gain: 0.0,
        age: 0,
        noise: 1,
        filtered: 0.0,
    };
}

#[derive(Debug, Clone, Copy)]
struct Channel {
    program: u8,
    volume: f32,
    expression: f32,
    pan_left: f32,
    pan_right: f32,
    /// Pitch bend, as a fraction of `bend_range`: −1 to just under 1.
    bend: f32,
    /// The pitch-bend range, in semitones: registered parameter 0.
    bend_range: f32,
    /// The registered parameter data entry addresses, `(MSB, LSB)`; `None` when a non-registered
    /// one was selected last, or none at all.
    registered: Option<(u8, u8)>,
    sustain: bool,
}

impl Channel {
    const INITIAL: Self = Self {
        program: 0,
        volume: 100.0 / 127.0,
        expression: 1.0,
        pan_left: std::f32::consts::FRAC_1_SQRT_2,
        pan_right: std::f32::consts::FRAC_1_SQRT_2,
        bend: 0.0,
        bend_range: 2.0,
        registered: None,
        sustain: false,
    };
}

/// The asset-free synthesizer. See the module documentation.
pub struct ProofreadingVoice {
    sample_rate: f32,
    /// `FAMILIES.len() × LEVELS.len()` tables, each `TABLE_LEN + 1` samples (the last repeats the
    /// first, for interpolation).
    tables: Vec<f32>,
    voices: [Voice; MAX_VOICES],
    channels: [Channel; 16],
    clock: u64,
}

impl std::fmt::Debug for ProofreadingVoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProofreadingVoice")
            .field("sample_rate", &self.sample_rate)
            .field("active_voices", &self.active_voices())
            .finish_non_exhaustive()
    }
}

impl ProofreadingVoice {
    /// A voice rendering at `sample_rate`. Computes every wavetable; call it off the audio thread.
    #[must_use]
    pub fn new(sample_rate: u32) -> Self {
        let mut tables = vec![0.0f32; FAMILIES.len() * LEVELS.len() * (TABLE_LEN + 1)];
        for (family_index, family) in FAMILIES.iter().enumerate() {
            for (level_index, limit) in LEVELS.iter().enumerate() {
                let offset = (family_index * LEVELS.len() + level_index) * (TABLE_LEN + 1);
                let table = &mut tables[offset..=offset + TABLE_LEN];
                for (sample, value) in table.iter_mut().enumerate().take(TABLE_LEN) {
                    let x = sample as f32 / TABLE_LEN as f32 * std::f32::consts::TAU;
                    *value = family
                        .harmonics
                        .iter()
                        .take(*limit)
                        .enumerate()
                        .map(|(h, amplitude)| amplitude * ((h + 1) as f32 * x).sin())
                        .sum();
                }
                let peak = table[..TABLE_LEN]
                    .iter()
                    .fold(0.0f32, |peak, value| peak.max(value.abs()))
                    .max(f32::EPSILON);
                for value in table.iter_mut() {
                    *value /= peak;
                }
                table[TABLE_LEN] = table[0];
            }
        }
        Self {
            sample_rate: sample_rate.max(1) as f32,
            tables,
            voices: [Voice::IDLE; MAX_VOICES],
            channels: [Channel::INITIAL; 16],
            clock: 0,
        }
    }

    /// How many voices are sounding, releases included.
    #[must_use]
    pub fn active_voices(&self) -> usize {
        self.voices
            .iter()
            .filter(|voice| voice.stage != Stage::Idle)
            .count()
    }

    fn frequency(key: u8, bend: f32) -> f32 {
        440.0 * 2f32.powf((f32::from(key) - 69.0 + bend) / 12.0)
    }

    /// The channel's bend in semitones.
    fn semitones(channel: &Channel) -> f32 {
        channel.bend * channel.bend_range
    }

    fn note_on(&mut self, channel: u8, key: u8, velocity: u8) {
        self.clock += 1;
        let state = self.channels[usize::from(channel & 0x0F)];
        let percussion = channel == PERCUSSION_CHANNEL;
        let frequency = Self::frequency(key, Self::semitones(&state));
        let nyquist = self.sample_rate * 0.5;
        let level = LEVELS
            .iter()
            .rposition(|harmonics| frequency * *harmonics as f32 <= nyquist)
            .unwrap_or(0);
        let slot = self.allocate();
        let velocity = f32::from(velocity) / 127.0;
        self.voices[slot] = Voice {
            stage: Stage::Attack,
            channel,
            key,
            pedal_held: false,
            family: usize::from(state.program / 8),
            level,
            percussion,
            phase: 0.0,
            increment: frequency / self.sample_rate * TABLE_LEN as f32,
            envelope: 0.0,
            velocity_gain: velocity * velocity,
            age: self.clock,
            noise: 0x9E37_79B9
                ^ u32::from(key) << 8
                ^ u32::try_from(self.clock & 0xFFFF).unwrap_or(0),
            filtered: 0.0,
        };
    }

    /// A free voice, or the one whose loss is least audible.
    fn allocate(&self) -> usize {
        if let Some(free) = self
            .voices
            .iter()
            .position(|voice| voice.stage == Stage::Idle)
        {
            return free;
        }
        let released = self
            .voices
            .iter()
            .enumerate()
            .filter(|(_, voice)| voice.stage == Stage::Release)
            .min_by(|(_, a), (_, b)| a.envelope.total_cmp(&b.envelope))
            .map(|(index, _)| index);
        released.unwrap_or_else(|| {
            self.voices
                .iter()
                .enumerate()
                .min_by_key(|(_, voice)| voice.age)
                .map_or(0, |(index, _)| index)
        })
    }

    fn note_off(&mut self, channel: u8, key: u8) {
        let sustain = self.channels[usize::from(channel & 0x0F)].sustain;
        for voice in &mut self.voices {
            if voice.stage != Stage::Idle
                && voice.stage != Stage::Release
                && voice.channel == channel
                && voice.key == key
                && !voice.pedal_held
            {
                if sustain {
                    voice.pedal_held = true;
                } else {
                    voice.stage = Stage::Release;
                }
                break;
            }
        }
    }

    fn controller(&mut self, channel: u8, controller: u8, value: u8) {
        let state = &mut self.channels[usize::from(channel & 0x0F)];
        let normalised = f32::from(value) / 127.0;
        match controller {
            7 => state.volume = normalised,
            11 => state.expression = normalised,
            10 => {
                let angle = normalised * std::f32::consts::FRAC_PI_2;
                state.pan_left = angle.cos();
                state.pan_right = angle.sin();
            }
            64 => {
                state.sustain = value >= 64;
                if !state.sustain {
                    for voice in &mut self.voices {
                        if voice.channel == channel && voice.pedal_held {
                            voice.pedal_held = false;
                            voice.stage = Stage::Release;
                        }
                    }
                }
            }
            120 => {
                for voice in &mut self.voices {
                    if voice.channel == channel {
                        *voice = Voice::IDLE;
                    }
                }
            }
            // RP-015: *Reset All Controllers* leaves the program and the pitch-bend range alone, and
            // returns the parameter selection to null.
            121 => {
                let (program, bend_range) = (state.program, state.bend_range);
                *state = Channel {
                    program,
                    bend_range,
                    ..Channel::INITIAL
                };
                self.retune(channel);
            }
            101 => state.registered = Some((value, state.registered.map_or(127, |(_, lsb)| lsb))),
            100 => state.registered = Some((state.registered.map_or(127, |(msb, _)| msb), value)),
            98 | 99 => state.registered = None,
            6 if state.registered == Some((0, 0)) => {
                state.bend_range = f32::from(value) + state.bend_range.fract();
                self.retune(channel);
            }
            38 if state.registered == Some((0, 0)) => {
                state.bend_range = state.bend_range.trunc() + f32::from(value.min(99)) / 100.0;
                self.retune(channel);
            }
            123 => {
                for voice in &mut self.voices {
                    if voice.channel == channel && voice.stage != Stage::Idle {
                        voice.stage = Stage::Release;
                        voice.pedal_held = false;
                    }
                }
            }
            _ => {}
        }
    }

    fn pitch_bend(&mut self, channel: u8, value: u16) {
        self.channels[usize::from(channel & 0x0F)].bend = (f32::from(value) - 8192.0) / 8192.0;
        self.retune(channel);
    }

    /// Move every sounding note of `channel` to the channel's current bend.
    fn retune(&mut self, channel: u8) {
        let bend = Self::semitones(&self.channels[usize::from(channel & 0x0F)]);
        let rate = self.sample_rate;
        for voice in &mut self.voices {
            if voice.channel == channel && voice.stage != Stage::Idle {
                voice.increment = Self::frequency(voice.key, bend) / rate * TABLE_LEN as f32;
            }
        }
    }
}

impl Output for ProofreadingVoice {
    fn message(&mut self, message: ChannelMessage) {
        let channel = message.channel & 0x0F;
        match message.kind {
            ChannelKind::NoteOn { key, velocity } => self.note_on(channel, key, velocity),
            ChannelKind::NoteOff { key, .. } => self.note_off(channel, key),
            ChannelKind::Controller { controller, value } => {
                self.controller(channel, controller, value);
            }
            ChannelKind::Program { program } => {
                self.channels[usize::from(channel)].program = program & 0x7F;
            }
            ChannelKind::PitchBend { value } => self.pitch_bend(channel, value),
            ChannelKind::KeyPressure { .. } | ChannelKind::ChannelPressure { .. } => {}
        }
    }

    fn release_all(&mut self) {
        for voice in &mut self.voices {
            if voice.stage != Stage::Idle {
                voice.stage = Stage::Release;
                voice.pedal_held = false;
            }
        }
        for channel in &mut self.channels {
            channel.sustain = false;
        }
    }

    fn reset(&mut self) {
        self.voices = [Voice::IDLE; MAX_VOICES];
        self.channels = [Channel::INITIAL; 16];
    }
}

impl Synth for ProofreadingVoice {
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let frames = left.len().min(right.len());
        left[..frames].fill(0.0);
        right[..frames].fill(0.0);
        let rate = self.sample_rate;
        let step = |seconds: f32| 1.0 / (seconds.max(0.0005) * rate);

        for voice in &mut self.voices {
            if voice.stage == Stage::Idle {
                continue;
            }
            let family = FAMILIES[voice.family.min(FAMILIES.len() - 1)];
            let channel = self.channels[usize::from(voice.channel)];
            let (attack, release) = if voice.percussion {
                (step(0.001), step(0.08))
            } else {
                (step(family.attack_s), step(family.release_s))
            };
            // Percussion always decays; a sustaining family falls towards its sustain level.
            let (decay, sustain) = if voice.percussion {
                (step(0.12), 0.0)
            } else {
                (step(family.decay_s), family.sustain)
            };
            let gain = voice.velocity_gain * channel.volume * channel.expression * MASTER_GAIN;
            let table_start = (voice.family.min(FAMILIES.len() - 1) * LEVELS.len() + voice.level)
                * (TABLE_LEN + 1);
            let table = &self.tables[table_start..=table_start + TABLE_LEN];
            // Pitched noise: a one-pole low-pass whose corner rises with the key.
            let colour = (f32::from(voice.key) / 127.0).mul_add(0.6, 0.05);

            for frame in 0..frames {
                match voice.stage {
                    Stage::Attack => {
                        voice.envelope += attack;
                        if voice.envelope >= 1.0 {
                            voice.envelope = 1.0;
                            voice.stage = Stage::Decay;
                        }
                    }
                    Stage::Decay => {
                        voice.envelope =
                            sustain + (voice.envelope - sustain) * (1.0 - decay * 4.0).max(0.0);
                        if sustain <= 0.0 && voice.envelope < 0.0005 {
                            voice.stage = Stage::Idle;
                        }
                    }
                    Stage::Release => {
                        voice.envelope -= release * voice.envelope.max(0.05) * 4.0;
                        if voice.envelope <= 0.0005 {
                            voice.envelope = 0.0;
                            voice.stage = Stage::Idle;
                        }
                    }
                    Stage::Idle => break,
                }

                let sample = if voice.percussion {
                    voice.noise ^= voice.noise << 13;
                    voice.noise ^= voice.noise >> 17;
                    voice.noise ^= voice.noise << 5;
                    let white = (voice.noise as f32 / u32::MAX as f32) * 2.0 - 1.0;
                    voice.filtered += colour * (white - voice.filtered);
                    voice.filtered
                } else {
                    let index = voice.phase as usize;
                    let fraction = voice.phase - index as f32;
                    let a = table[index % TABLE_LEN];
                    let b = table[index % TABLE_LEN + 1];
                    voice.phase += voice.increment;
                    if voice.phase >= TABLE_LEN as f32 {
                        voice.phase -= TABLE_LEN as f32;
                    }
                    (b - a).mul_add(fraction, a)
                };
                let value = sample * voice.envelope * gain;
                left[frame] += value * channel.pan_left;
                right[frame] += value * channel.pan_right;
            }
        }

        // A soft limiter: transparent at proofreading levels, never a hard clip when many notes
        // coincide.
        for sample in left[..frames].iter_mut().chain(right[..frames].iter_mut()) {
            *sample /= 1.0 + sample.abs();
        }
    }
}

#[cfg(test)]
mod tests;
