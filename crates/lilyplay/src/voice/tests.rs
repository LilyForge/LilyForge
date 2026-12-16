// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use super::*;

const RATE: u32 = 48_000;

fn message(channel: u8, kind: ChannelKind) -> ChannelMessage {
    ChannelMessage { channel, kind }
}

fn render(voice: &mut ProofreadingVoice, frames: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut left, mut right) = (vec![0.0; frames], vec![0.0; frames]);
    for (l, r) in left.chunks_mut(512).zip(right.chunks_mut(512)) {
        voice.render(l, r);
    }
    (left, right)
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// The dominant period, by counting upward zero crossings.
fn frequency(samples: &[f32]) -> f32 {
    let crossings: Vec<usize> = samples
        .windows(2)
        .enumerate()
        .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
        .map(|(i, _)| i)
        .collect();
    let span = (crossings.last().unwrap() - crossings.first().unwrap()) as f32;
    (crossings.len() - 1) as f32 * RATE as f32 / span
}

#[test]
fn a_note_sounds_at_its_pitch_and_falls_silent_after_its_release() {
    let mut voice = ProofreadingVoice::new(RATE);
    // A flute (program 73, pipe family: nearly sinusoidal) on A4.
    voice.message(message(0, ChannelKind::Program { program: 73 }));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 69,
            velocity: 100,
        },
    ));
    let (left, _) = render(&mut voice, RATE as usize / 2);
    let pitch = frequency(&left[RATE as usize / 10..]);
    assert!((pitch - 440.0).abs() < 2.0, "pitch {pitch}");
    assert!(rms(&left[RATE as usize / 4..]) > 0.01);

    voice.message(message(
        0,
        ChannelKind::NoteOff {
            key: 69,
            velocity: 64,
        },
    ));
    let (tail, _) = render(&mut voice, RATE as usize);
    assert!(rms(&tail[RATE as usize / 2..]) < 1e-6);
    assert_eq!(voice.active_voices(), 0);
}

#[test]
fn pitch_bend_moves_a_sounding_note() {
    let mut voice = ProofreadingVoice::new(RATE);
    voice.message(message(0, ChannelKind::Program { program: 73 }));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 69,
            velocity: 100,
        },
    ));
    render(&mut voice, 4800);
    // Full upward bend: two semitones.
    voice.message(message(0, ChannelKind::PitchBend { value: 16383 }));
    let (left, _) = render(&mut voice, RATE as usize / 2);
    let expected = 440.0 * 2f32.powf(2.0 / 12.0);
    let pitch = frequency(&left[4800..]);
    assert!((pitch - expected).abs() < 3.0, "pitch {pitch}");
}

/// Registered parameter 0 widens the bend: at a range of twelve, a full bend is an octave — how a
/// glissando's slide reaches its target (`crate::slide`). A non-registered selection, and a reset
/// of the controllers, leave the range where it was.
#[test]
fn registered_parameter_0_sets_the_bend_range() {
    let controller = |controller, value| message(0, ChannelKind::Controller { controller, value });
    let mut voice = ProofreadingVoice::new(RATE);
    voice.message(message(0, ChannelKind::Program { program: 73 }));
    for (number, value) in [(101, 0), (100, 0), (6, 12), (38, 0), (101, 127), (100, 127)] {
        voice.message(controller(number, value));
    }
    // A data entry with the selection null, then under a non-registered parameter: both ignored.
    voice.message(controller(6, 5));
    voice.message(controller(99, 0));
    voice.message(controller(98, 0));
    voice.message(controller(6, 5));
    voice.message(controller(121, 0));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 57,
            velocity: 100,
        },
    ));
    render(&mut voice, 4800);
    voice.message(message(0, ChannelKind::PitchBend { value: 16383 }));
    let (left, _) = render(&mut voice, RATE as usize / 2);
    let pitch = frequency(&left[4800..]);
    assert!((pitch - 440.0).abs() < 3.0, "pitch {pitch}");
}

#[test]
fn volume_expression_and_pan_shape_the_output() {
    let loud = {
        let mut voice = ProofreadingVoice::new(RATE);
        voice.message(message(
            0,
            ChannelKind::NoteOn {
                key: 60,
                velocity: 127,
            },
        ));
        rms(&render(&mut voice, 4800).0)
    };
    let quiet = {
        let mut voice = ProofreadingVoice::new(RATE);
        voice.message(message(
            0,
            ChannelKind::Controller {
                controller: 7,
                value: 30,
            },
        ));
        voice.message(message(
            0,
            ChannelKind::NoteOn {
                key: 60,
                velocity: 127,
            },
        ));
        rms(&render(&mut voice, 4800).0)
    };
    assert!(quiet < loud / 3.0, "{quiet} vs {loud}");

    let mut voice = ProofreadingVoice::new(RATE);
    voice.message(message(
        0,
        ChannelKind::Controller {
            controller: 10,
            value: 0,
        },
    ));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 60,
            velocity: 127,
        },
    ));
    let (left, right) = render(&mut voice, 4800);
    assert!(rms(&right) < rms(&left) / 100.0);
}

#[test]
fn the_sustain_pedal_holds_released_notes_until_it_lifts() {
    let mut voice = ProofreadingVoice::new(RATE);
    voice.message(message(0, ChannelKind::Program { program: 73 }));
    voice.message(message(
        0,
        ChannelKind::Controller {
            controller: 64,
            value: 127,
        },
    ));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 72,
            velocity: 100,
        },
    ));
    render(&mut voice, 4800);
    voice.message(message(
        0,
        ChannelKind::NoteOff {
            key: 72,
            velocity: 64,
        },
    ));
    let (held, _) = render(&mut voice, RATE as usize);
    assert!(rms(&held[RATE as usize / 2..]) > 0.01);
    voice.message(message(
        0,
        ChannelKind::Controller {
            controller: 64,
            value: 0,
        },
    ));
    let (tail, _) = render(&mut voice, RATE as usize);
    assert!(rms(&tail[RATE as usize / 2..]) < 1e-6);
}

#[test]
fn high_notes_use_band_limited_tables() {
    let mut voice = ProofreadingVoice::new(RATE);
    // C8 on a brass program: eight harmonics would reach 33 kHz.
    voice.message(message(0, ChannelKind::Program { program: 56 }));
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 108,
            velocity: 100,
        },
    ));
    let used = voice
        .voices
        .iter()
        .find(|v| v.stage != Stage::Idle)
        .unwrap();
    assert_eq!(LEVELS[used.level], 4);
    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 36,
            velocity: 100,
        },
    ));
    let low = voice.voices.iter().find(|v| v.key == 36).unwrap();
    assert_eq!(LEVELS[low.level], 8);
}

#[test]
fn voices_are_stolen_rather_than_allocated() {
    let mut voice = ProofreadingVoice::new(RATE);
    for key in 0..(MAX_VOICES as u8 + 20) {
        voice.message(message(0, ChannelKind::NoteOn { key, velocity: 80 }));
    }
    assert_eq!(voice.active_voices(), MAX_VOICES);
    // The oldest note went first.
    assert!(!voice
        .voices
        .iter()
        .any(|v| v.key == 0 && v.stage != Stage::Idle));
    assert!(voice.voices.iter().any(|v| v.key == MAX_VOICES as u8 + 19));
}

#[test]
fn percussion_decays_by_itself_and_reset_silences_at_once() {
    let mut voice = ProofreadingVoice::new(RATE);
    voice.message(message(
        9,
        ChannelKind::NoteOn {
            key: 38,
            velocity: 120,
        },
    ));
    let (hit, _) = render(&mut voice, RATE as usize);
    assert!(rms(&hit[..2400]) > 0.001);
    assert!(rms(&hit[RATE as usize / 2..]) < 1e-6);

    voice.message(message(
        0,
        ChannelKind::NoteOn {
            key: 60,
            velocity: 120,
        },
    ));
    render(&mut voice, 2400);
    voice.reset();
    assert_eq!(voice.active_voices(), 0);
    assert!(rms(&render(&mut voice, 512).0) == 0.0);
}

#[test]
fn many_simultaneous_notes_never_clip() {
    let mut voice = ProofreadingVoice::new(RATE);
    for key in 40..(40 + MAX_VOICES as u8) {
        voice.message(message(0, ChannelKind::NoteOn { key, velocity: 127 }));
    }
    let (left, right) = render(&mut voice, 9600);
    assert!(left.iter().chain(&right).all(|s| s.abs() < 1.0));
}
