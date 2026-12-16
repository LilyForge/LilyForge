// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use super::*;
use crate::testing::{file, TrackBytes};

const LILYPOND_2_26: &[u8] = include_bytes!("../../tests/fixtures/two-staves.midi");

fn note_on(event: &TimedEvent) -> Option<u8> {
    match event.message.kind {
        ChannelKind::NoteOn { key, .. } => Some(key),
        _ => None,
    }
}

#[test]
fn merges_tracks_in_tick_then_track_order_and_times_them_through_the_tempo_map() {
    let timeline = MidiTimeline::from_bytes(LILYPOND_2_26, Limits::DEFAULT).unwrap();
    assert_eq!(timeline.ppq(), 384);
    assert_eq!(timeline.tracks().len(), 3);
    assert!(!timeline.tracks()[0].is_audible());
    assert_eq!(timeline.tracks()[1].notes, 11);
    assert_eq!(timeline.tracks()[2].channels, 0b10);

    let events = timeline.events();
    assert!(events
        .windows(2)
        .all(|pair| (pair[0].tick, pair[0].track) <= (pair[1].tick, pair[1].track)));
    // At tick 0 the flute's program and note come before the cello's.
    let first_notes: Vec<_> = events.iter().filter_map(note_on).take(3).collect();
    assert_eq!(first_notes, vec![72, 48, 40]);

    // 3840 ticks at 666,666 µs per quarter, then 1536 at 500,000.
    assert_eq!(
        timeline.duration_micros(),
        3840 * 666_666 / 384 + 1536 * 500_000 / 384
    );
    let e = events
        .iter()
        .find(|event| note_on(event) == Some(88))
        .unwrap();
    assert_eq!((e.tick, e.micros), (3840, 6_666_660));
}

#[test]
fn positions_report_bars_beats_and_tempo() {
    let timeline = MidiTimeline::from_bytes(LILYPOND_2_26, Limits::DEFAULT).unwrap();
    let at = timeline.position(6_666_660 + 500_000);
    assert_eq!(at.tick, 3840 + 384);
    assert_eq!((at.bar_beat.bar, at.bar_beat.beat), (3, 4));
    assert_eq!(at.micros_per_quarter, 500_000);
    // Past the end clamps to the end.
    assert_eq!(
        timeline.position(u64::MAX).micros,
        timeline.duration_micros()
    );
}

fn chased(timeline: &MidiTimeline, index: usize) -> ChaseState {
    let mut state = ChaseState::default();
    timeline.chase_into(index, &mut state);
    state
}

fn replayed(timeline: &MidiTimeline, index: usize) -> ChaseState {
    let mut state = ChaseState::default();
    for event in &timeline.events()[..index] {
        state.apply(event);
    }
    state
}

#[test]
fn chase_restores_programs_controllers_bend_and_held_notes() {
    let track = TrackBytes::default()
        .raw(0, &[0xC2, 40])
        .raw(0, &[0xB2, 7, 90])
        .raw(0, &[0xB2, 64, 127])
        .raw(0, &[0xE2, 0, 0x50])
        .note(0, 2, 60, 80)
        .note(10, 2, 64, 70)
        .off(10, 2, 60)
        .raw(0, &[0xB2, 121, 0])
        .end(100);
    let timeline =
        MidiTimeline::from_file(&smf::read(&file(0, 96, &[track]), Limits::DEFAULT).unwrap());

    // Just before the note-off at tick 20: both notes held, all state set.
    let index = timeline.events().iter().position(|e| e.tick == 20).unwrap();
    let state = chased(&timeline, index);
    let channel = state.channels[2];
    assert_eq!(channel.program, Some(40));
    assert_eq!(channel.controllers[7], 90);
    assert_ne!(channel.controllers_set & (1 << 64), 0);
    assert_eq!(channel.pitch_bend, Some(0x50 << 7));
    assert_eq!(state.held[2][60].count, 1);
    assert_eq!(
        state.held[2][64],
        HeldNote {
            count: 1,
            velocity: 70,
            track: 0
        }
    );

    // After reset-all-controllers the program survives and the controllers do not.
    let end = chased(&timeline, timeline.events().len());
    assert_eq!(end.channels[2].program, Some(40));
    assert_eq!(end.channels[2].controllers_set, 0);
    assert_eq!(end.channels[2].pitch_bend, None);
    assert_eq!(end.held[2][60].count, 0);
}

#[test]
fn checkpoints_agree_with_a_full_replay() {
    // Enough events to cross several checkpoints, with notes held across each boundary.
    let mut track = TrackBytes::default();
    for n in 0..(CHECKPOINT_INTERVAL as u32 * 3 / 2) {
        let key = 36 + (n % 48) as u8;
        track = track.note(1, n as u8 % 16, key, 1 + (n % 126) as u8);
        if n % 3 == 0 {
            track = track.raw(
                0,
                &[0xB0 | (n as u8 % 16), (n % 100) as u8, (n % 128) as u8],
            );
        }
        if n % 2 == 1 {
            track = track.off(0, n as u8 % 16, key);
        }
    }
    let timeline = MidiTimeline::from_file(
        &smf::read(&file(0, 96, &[track.end(0)]), Limits::DEFAULT).unwrap(),
    );
    assert!(timeline.events().len() > CHECKPOINT_INTERVAL * 2);
    for index in [
        0,
        1,
        CHECKPOINT_INTERVAL - 1,
        CHECKPOINT_INTERVAL,
        CHECKPOINT_INTERVAL + 7,
        timeline.events().len(),
    ] {
        assert_eq!(
            chased(&timeline, index),
            replayed(&timeline, index),
            "index {index}"
        );
    }
}

#[test]
fn index_at_finds_the_first_event_not_before_a_time() {
    let track = TrackBytes::default()
        .note(0, 0, 60, 1)
        .off(96, 0, 60)
        .note(0, 0, 62, 1)
        .end(96);
    let timeline =
        MidiTimeline::from_file(&smf::read(&file(0, 96, &[track]), Limits::DEFAULT).unwrap());
    assert_eq!(timeline.index_at(0), 0);
    assert_eq!(timeline.index_at(1), 1);
    assert_eq!(timeline.index_at(500_000), 1);
    assert_eq!(timeline.index_at(500_001), 3);
    assert_eq!(timeline.duration_micros(), 1_000_000);
}
