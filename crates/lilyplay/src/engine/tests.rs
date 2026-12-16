// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::sync::Arc;

use super::*;
use crate::control::{Control, TransportState};
use crate::smf::{self, ChannelKind, ChannelMessage, Limits};
use crate::testing::{file, TrackBytes};
use crate::timeline::MidiTimeline;

/// A synth that writes, into the left channel, a marker at the frame each note-on arrives.
#[derive(Debug, Default)]
struct Marker {
    frames: u64,
    onsets: Vec<(u64, u8)>,
}

impl Output for Marker {
    fn message(&mut self, message: ChannelMessage) {
        if let ChannelKind::NoteOn { key, .. } = message.kind {
            self.onsets.push((self.frames, key));
        }
    }
    fn release_all(&mut self) {}
    fn reset(&mut self) {}
}

impl Synth for Marker {
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        left.fill(0.0);
        right.fill(0.0);
        self.frames += left.len() as u64;
    }
}

/// Notes every 250 ms at 120 BPM and 96 PPQ: an eighth is 48 ticks.
fn eighths(count: u8) -> Arc<MidiTimeline> {
    let mut track = TrackBytes::default();
    for n in 0..count {
        track = track.note(0, 0, 60 + n, 90).off(48, 0, 60 + n);
    }
    Arc::new(MidiTimeline::from_file(
        &smf::read(&file(0, 96, &[track.end(0)]), Limits::DEFAULT).unwrap(),
    ))
}

fn render(engine: &mut Engine<Marker>, blocks: usize, block: usize) {
    let (mut left, mut right) = (vec![0.0; block], vec![0.0; block]);
    for _ in 0..blocks {
        engine.render(&mut left, &mut right);
    }
}

#[test]
fn events_reach_the_synth_at_their_frame_offset_whatever_the_block_size() {
    for block in [64, 441, 512, 1024, 4096] {
        let control = Arc::new(Control::new());
        let sequencer = Sequencer::new(eighths(8), Arc::clone(&control));
        let mut engine = Engine::new(sequencer, Marker::default(), 44_100);
        control.request_state(TransportState::Playing);
        render(&mut engine, 44_100 * 3 / block + 1, block);
        let expected: Vec<(u64, u8)> = (0..8u8).map(|n| (u64::from(n) * 11_025, 60 + n)).collect();
        let onsets = &engine.synth().onsets;
        assert_eq!(onsets.len(), 8, "block {block}");
        for ((frame, key), (want_frame, want_key)) in onsets.iter().zip(&expected) {
            assert_eq!(key, want_key);
            // Placement is exact to the frame except where a block boundary's integer division
            // rounds: never more than one frame.
            assert!(
                frame.abs_diff(*want_frame) <= 1,
                "block {block}: {frame} vs {want_frame}"
            );
        }
    }
}

#[test]
fn double_speed_halves_the_frame_distance_between_events() {
    let control = Arc::new(Control::new());
    control.request_speed(200);
    let sequencer = Sequencer::new(eighths(4), Arc::clone(&control));
    let mut engine = Engine::new(sequencer, Marker::default(), 48_000);
    control.request_state(TransportState::Playing);
    render(&mut engine, 100, 512);
    let frames: Vec<u64> = engine
        .synth()
        .onsets
        .iter()
        .map(|(frame, _)| *frame)
        .collect();
    assert_eq!(frames, vec![0, 6000, 12_000, 18_000]);
    assert_eq!(control.published().0, TransportState::Ended);
}

#[test]
fn a_paused_engine_keeps_rendering_but_does_not_advance() {
    let control = Arc::new(Control::new());
    let sequencer = Sequencer::new(eighths(8), Arc::clone(&control));
    let mut engine = Engine::new(sequencer, Marker::default(), 48_000);
    control.request_state(TransportState::Playing);
    render(&mut engine, 30, 512);
    control.request_state(TransportState::Paused);
    render(&mut engine, 1, 512);
    let held = control.published();
    render(&mut engine, 200, 512);
    assert_eq!(control.published(), (TransportState::Paused, held.1));
    // The synth was still asked for audio, so a release tail is not cut off.
    assert_eq!(engine.synth().frames, 231 * 512);
}

/// A synth that renders a constant level into both channels, whatever it is told.
#[derive(Debug)]
struct Level(f32);

impl Output for Level {
    fn message(&mut self, _message: ChannelMessage) {}
    fn release_all(&mut self) {}
    fn reset(&mut self) {}
}

impl Synth for Level {
    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        left.fill(self.0);
        right.fill(-self.0);
    }
}

fn engine_at(level: f32) -> (Engine<Level>, Arc<Control>) {
    let control = Arc::new(Control::new());
    let engine = Engine::new(
        Sequencer::new(eighths(1), Arc::clone(&control)),
        Level(level),
        48_000,
    );
    (engine, control)
}

#[test]
fn the_output_is_raised_by_the_reference_gain_and_the_requested_volume() {
    let (mut engine, control) = engine_at(0.01);
    let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
    engine.render(&mut left, &mut right);
    let reference = 10.0_f32.powf(REFERENCE_GAIN_DB / 20.0) * 0.01;
    assert!((left[511] - reference).abs() < 1e-5, "{}", left[511]);
    assert!((right[511] + reference).abs() < 1e-5);

    control.request_volume_db(-6);
    engine.render(&mut left, &mut right);
    // Ramped across the block, never stepped: the first sample is still near the old gain.
    assert!(
        (left[0] - reference).abs() < reference * 0.01,
        "{}",
        left[0]
    );
    let lowered = reference * 10.0_f32.powf(-6.0 / 20.0);
    assert!(
        (left[511] - lowered).abs() < 1e-5,
        "{} vs {lowered}",
        left[511]
    );

    control.request_volume_db(40);
    assert_eq!(control.volume_db(), crate::control::MAX_VOLUME_DB);
}

#[test]
fn the_limiter_holds_a_loud_tutti_under_the_limit_and_lets_go_of_it() {
    let (mut engine, _control) = engine_at(0.9);
    let (mut left, mut right) = (vec![0.0; 512], vec![0.0; 512]);
    for _ in 0..20 {
        engine.render(&mut left, &mut right);
        assert!(left
            .iter()
            .chain(&right)
            .all(|sample| sample.abs() <= LIMIT + 1e-6));
    }
    assert!(
        left[511] > LIMIT * 0.99,
        "the limiter holds the level at the limit, not below it"
    );

    // After the loud passage, a quiet one comes back to its full raised level once released.
    let (mut quiet, control) = engine_at(0.9);
    for _ in 0..4 {
        quiet.render(&mut left, &mut right);
    }
    quiet.synth_mut().0 = 0.01;
    for _ in 0..200 {
        quiet.render(&mut left, &mut right);
    }
    let reference = 10.0_f32.powf((REFERENCE_GAIN_DB + control.volume_db() as f32) / 20.0) * 0.01;
    assert!(
        (left[511] - reference).abs() < reference * 0.02,
        "{} vs {reference}",
        left[511]
    );
}

#[test]
fn a_sample_that_is_not_a_number_is_silenced_rather_than_passed_on() {
    let (mut engine, _control) = engine_at(f32::NAN);
    let (mut left, mut right) = (vec![1.0; 64], vec![1.0; 64]);
    engine.render(&mut left, &mut right);
    assert!(left.iter().chain(&right).all(|sample| *sample == 0.0));
}
