// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use proptest::prelude::*;

use super::*;
use crate::smf::{self, Limits};
use crate::testing::{file, Heard, Recorder, TrackBytes};

/// Two tracks at 120 BPM, 96 PPQ: a quarter is 500 ms.
///
/// - track 0: C4 held for two quarters from 0, then E4 for one quarter at 1 s;
/// - track 1: G3 on channel 1 for four quarters from 0, with program 40.
fn fixture() -> Arc<MidiTimeline> {
    let a = TrackBytes::default()
        .note(0, 0, 60, 90)
        .off(192, 0, 60)
        .note(0, 0, 64, 80)
        .off(96, 0, 64)
        .end(0);
    let b = TrackBytes::default()
        .raw(0, &[0xC1, 40])
        .note(0, 1, 55, 70)
        .off(384, 1, 55)
        .end(0);
    Arc::new(MidiTimeline::from_file(
        &smf::read(&file(1, 96, &[a, b]), Limits::DEFAULT).unwrap(),
    ))
}

fn on(channel: u8, key: u8, velocity: u8) -> Heard {
    Heard::Message(ChannelMessage {
        channel,
        kind: ChannelKind::NoteOn { key, velocity },
    })
}

fn off(channel: u8, key: u8) -> Heard {
    Heard::Message(ChannelMessage {
        channel,
        kind: ChannelKind::NoteOff { key, velocity: 64 },
    })
}

/// Drive a [`PortScheduler`] in virtual time, returning `(wall time, heard)` pairs.
fn run_port(
    scheduler: &mut PortScheduler,
    until_wall: u64,
    mut step: impl FnMut(u64),
) -> Vec<(u64, Heard)> {
    let mut now = 0;
    let mut out = Vec::new();
    while now <= until_wall {
        step(now);
        let mut recorder = Recorder::default();
        let next = scheduler.poll(now, &mut recorder);
        out.extend(recorder.heard.into_iter().map(|heard| (now, heard)));
        assert!(
            next > now,
            "a scheduler must always ask to wake in the future"
        );
        now = next;
    }
    out
}

#[test]
fn a_port_scheduler_sends_each_event_at_its_time() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(&control)));
    control.request_state(TransportState::Playing);
    let heard = run_port(&mut scheduler, 2_100_000, |_| {});

    let notes: Vec<(u64, Heard)> = heard
        .into_iter()
        .filter(|(_, heard)| matches!(heard, Heard::Message(m) if matches!(m.kind, ChannelKind::NoteOn { .. } | ChannelKind::NoteOff { .. })))
        .collect();
    assert_eq!(
        notes,
        vec![
            (0, on(0, 60, 90)),
            (0, on(1, 55, 70)),
            (1_000_000, off(0, 60)),
            (1_000_000, on(0, 64, 80)),
            (1_500_000, off(0, 64)),
            (2_000_000, off(1, 55)),
        ]
    );
    assert_eq!(control.published(), (TransportState::Ended, 2_000_000));
    assert_eq!(control.requested_state(), TransportState::Paused);
}

#[test]
fn half_speed_doubles_every_wall_clock_interval() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    control.request_speed(50);
    control.request_state(TransportState::Playing);
    let mut scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(&control)));
    let heard = run_port(&mut scheduler, 4_100_000, |_| {});
    let e_on = heard.iter().find(|(_, h)| *h == on(0, 64, 80)).unwrap().0;
    let g_off = heard.iter().find(|(_, h)| *h == off(1, 55)).unwrap().0;
    assert_eq!((e_on, g_off), (2_000_000, 4_000_000));
}

#[test]
fn seeking_into_held_notes_restores_state_and_strikes_them_again() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut sequencer = Sequencer::new(timeline, Arc::clone(&control));
    control.request_state(TransportState::Playing);
    control.request_seek(750_000);
    let mut recorder = Recorder::default();
    sequencer.apply_requests(&mut recorder);
    assert_eq!(sequencer.state(), TransportState::Playing);
    assert_eq!(sequencer.micros(), 750_000);
    assert_eq!(
        recorder.heard,
        vec![
            Heard::Reset,
            on(0, 60, 90),
            Heard::Message(ChannelMessage {
                channel: 1,
                kind: ChannelKind::Program { program: 40 }
            }),
            on(1, 55, 70),
        ]
    );
    // The next event due is C4's release at 1 s.
    assert_eq!(sequencer.next_event_micros(), Some(1_000_000));
}

/// A seek into a slide `crate::slide` sounds restores its bend range as one parameter write —
/// select registered parameter 0, enter the range, restore the selection — and then the bend, so
/// the held note resumes at the pitch it had reached. Replaying the controllers in numeric order
/// would enter the range before selecting the parameter, and a synthesizer would drop it.
#[test]
fn seeking_into_a_slide_restores_its_bend_range_before_its_bend() {
    let track = TrackBytes::default()
        .raw(0, &[0xB0, 101, 0])
        .raw(0, &[0xB0, 100, 0])
        .raw(0, &[0xB0, 6, 12])
        .raw(0, &[0xB0, 38, 0])
        .raw(0, &[0xB0, 101, 127])
        .raw(0, &[0xB0, 100, 127])
        .note(0, 0, 60, 90)
        .raw(96, &[0xE0, 0x00, 0x50])
        .off(96, 0, 60)
        .end(0);
    let timeline = Arc::new(MidiTimeline::from_file(
        &smf::read(&file(1, 96, &[track]), Limits::DEFAULT).unwrap(),
    ));
    let control = Arc::new(Control::new());
    let mut sequencer = Sequencer::new(timeline, Arc::clone(&control));
    control.request_state(TransportState::Playing);
    control.request_seek(750_000);
    let mut recorder = Recorder::default();
    sequencer.apply_requests(&mut recorder);
    let controller = |controller, value| {
        Heard::Message(ChannelMessage {
            channel: 0,
            kind: ChannelKind::Controller { controller, value },
        })
    };
    assert_eq!(
        recorder.heard,
        vec![
            Heard::Reset,
            controller(100, 127),
            controller(101, 127),
            controller(101, 0),
            controller(100, 0),
            controller(6, 12),
            controller(38, 0),
            controller(101, 127),
            controller(100, 127),
            Heard::Message(ChannelMessage {
                channel: 0,
                kind: ChannelKind::PitchBend { value: 0x50 << 7 }
            }),
            on(0, 60, 90),
        ]
    );
}

#[test]
fn pause_releases_and_resume_chases_from_the_paused_position() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(&control)));
    let heard = run_port(&mut scheduler, 1_800_000, |now| match now {
        0 => control.request_state(TransportState::Playing),
        n if (1_200_000..1_205_000).contains(&n) => control.request_state(TransportState::Paused),
        n if (1_600_000..1_605_000).contains(&n) => control.request_state(TransportState::Playing),
        _ => {}
    });
    let pause = heard
        .iter()
        .position(|(_, h)| *h == Heard::ReleaseAll)
        .unwrap();
    let paused_at = heard[pause].0;
    let (state, position) = control.published();
    assert_eq!(state, TransportState::Playing);
    // Four hundred milliseconds of pause did not advance the playhead.
    assert!(position < 1_800_000 - 390_000, "position {position}");
    // Resuming reset the output and struck the notes held at the paused position again.
    let resume = heard[pause..]
        .iter()
        .position(|(_, h)| *h == Heard::Reset)
        .unwrap()
        + pause;
    assert!(heard[resume].0 > paused_at);
    assert!(heard[resume..].contains(&(heard[resume].0, on(0, 64, 80))));
    assert!(heard[resume..].contains(&(heard[resume].0, on(1, 55, 70))));
}

#[test]
fn muting_a_track_releases_its_notes_and_silences_its_attacks() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(&control)));
    let heard = run_port(&mut scheduler, 1_600_000, |now| {
        if now == 0 {
            control.request_state(TransportState::Playing);
        }
        if (500_000..505_000).contains(&now) {
            let mut muted = TrackMask::NONE;
            muted.set(0, true);
            control.request_audible(TrackMask::audible(&muted, &TrackMask::NONE));
        }
    });
    let release = heard.iter().find(|(_, h)| *h == off(0, 60)).unwrap();
    assert!(
        (500_000..505_000).contains(&release.0),
        "released at the mute, not at 1 s"
    );
    assert!(!heard.iter().any(|(_, h)| *h == on(0, 64, 80)));
    assert!(!heard.iter().any(|(_, h)| *h == off(0, 64)));
}

#[test]
fn stop_resets_to_the_start_and_play_after_the_end_starts_over() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut sequencer = Sequencer::new(timeline, Arc::clone(&control));
    let mut recorder = Recorder::default();
    control.request_state(TransportState::Playing);
    sequencer.apply_requests(&mut recorder);
    sequencer.advance_wall(3_000_000);
    while sequencer.pop_due(3_000_000).is_some() {}
    sequencer.finish(&mut recorder);
    assert_eq!(sequencer.state(), TransportState::Ended);

    control.request_state(TransportState::Playing);
    sequencer.apply_requests(&mut recorder);
    assert_eq!(
        (sequencer.state(), sequencer.micros()),
        (TransportState::Playing, 0)
    );

    sequencer.advance_wall(700_000);
    control.request_state(TransportState::Stopped);
    sequencer.apply_requests(&mut recorder);
    assert_eq!(
        (sequencer.state(), sequencer.micros()),
        (TransportState::Stopped, 0)
    );
    assert_eq!(recorder.heard.last(), Some(&Heard::Reset));
}

#[test]
fn a_paused_transport_can_be_positioned_without_sounding() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut sequencer = Sequencer::new(timeline, Arc::clone(&control));
    let mut recorder = Recorder::default();
    control.request_state(TransportState::Paused);
    control.request_seek(1_250_000);
    sequencer.apply_requests(&mut recorder);
    assert_eq!(
        (sequencer.state(), sequencer.micros()),
        (TransportState::Paused, 1_250_000)
    );
    assert!(recorder.heard.is_empty());
    assert!(sequencer.pop_due(u64::MAX).is_none());
}

#[test]
fn a_seek_while_stopped_is_ignored() {
    let timeline = fixture();
    let control = Arc::new(Control::new());
    let mut sequencer = Sequencer::new(timeline, Arc::clone(&control));
    control.request_seek(1_000_000);
    sequencer.apply_requests(&mut Recorder::default());
    assert_eq!(
        (sequencer.state(), sequencer.micros()),
        (TransportState::Stopped, 0)
    );
}

#[test]
fn playheads_carry_their_fractions() {
    let mut blocks = Playhead::default();
    for _ in 0..1_000_000 {
        blocks.advance_frames(512, 44_100, 100);
    }
    let whole = Playhead::default().advance_frames(512_000_000, 44_100, 100);
    assert_eq!(blocks.micros(), whole);

    let mut wall = Playhead::default();
    for _ in 0..999 {
        wall.advance_wall(3, 33);
    }
    assert_eq!(wall.micros(), 999 * 3 * 33 / 100);
}

proptest! {
    #[test]
    fn frame_advances_are_exact_at_any_speed_and_block_size(
        blocks in proptest::collection::vec(1u64..4096, 1..200),
        rate in prop::sample::select(vec![22_050u32, 44_100, 48_000, 96_000]),
        speed in 25u32..=200,
    ) {
        let mut head = Playhead::default();
        for frames in &blocks {
            head.advance_frames(*frames, rate, speed);
        }
        let total: u64 = blocks.iter().sum();
        let exact = u128::from(total) * 1_000_000 * u128::from(speed) / (100 * u128::from(rate));
        prop_assert_eq!(u128::from(head.micros()), exact);
    }
}
