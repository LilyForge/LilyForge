// SPDX-License-Identifier: MIT OR Apache-2.0

//! The real-time contract, measured: once a session has started, rendering allocates nothing.
//!
//! `allocation-counter` replaces the global allocator in this test binary only and counts, per
//! thread, the allocations made inside `measure`. The workload is deliberately hostile: dense notes
//! across sixteen channels, controllers, pitch bend, seeks into held chords, speed changes, mute and
//! solo, pause and resume, and running off the end.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::sync::Arc;

use lilyplay::control::{Control, TrackMask, TransportState};
use lilyplay::engine::Engine;
use lilyplay::scheduler::{Output, PortScheduler, Sequencer};
use lilyplay::smf::{ChannelMessage, Limits};
use lilyplay::timeline::MidiTimeline;
use lilyplay::voice::ProofreadingVoice;

fn vlq(mut value: u32, out: &mut Vec<u8>) {
    let mut bytes = vec![(value & 0x7F) as u8];
    value >>= 7;
    while value > 0 {
        bytes.push((value & 0x7F) as u8 | 0x80);
        value >>= 7;
    }
    out.extend(bytes.iter().rev());
}

/// Sixteen tracks, one per channel, each with a chord every quarter, controllers and bends.
fn dense_file() -> Vec<u8> {
    let mut out = b"MThd".to_vec();
    out.extend(6u32.to_be_bytes());
    out.extend(1u16.to_be_bytes());
    out.extend(16u16.to_be_bytes());
    out.extend(96u16.to_be_bytes());
    for channel in 0u8..16 {
        let mut body = Vec::new();
        let event = |delta: u32, bytes: &[u8], body: &mut Vec<u8>| {
            vlq(delta, body);
            body.extend_from_slice(bytes);
        };
        event(0, &[0xC0 | channel, channel * 7], &mut body);
        for beat in 0u8..200 {
            let root = 36 + (beat.wrapping_mul(5) % 48);
            event(0, &[0xB0 | channel, 7, 60 + beat % 60], &mut body);
            event(0, &[0xE0 | channel, beat % 128, 0x40], &mut body);
            for interval in [0, 4, 7, 11] {
                event(0, &[0x90 | channel, root + interval, 70], &mut body);
            }
            for interval in [0, 4, 7, 11] {
                event(
                    if interval == 0 { 90 } else { 0 },
                    &[0x90 | channel, root + interval, 0],
                    &mut body,
                );
            }
            event(
                6,
                &[0xB0 | channel, 64, if beat % 2 == 0 { 127 } else { 0 }],
                &mut body,
            );
        }
        event(0, &[0xFF, 0x2F, 0], &mut body);
        out.extend(b"MTrk");
        out.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        out.extend(body);
    }
    out
}

#[test]
fn rendering_a_hostile_session_allocates_nothing() {
    let timeline = MidiTimeline::from_bytes(&dense_file(), Limits::DEFAULT).unwrap();
    assert!(timeline.events().len() > 30_000);
    let duration = timeline.duration_micros();
    let control = Arc::new(Control::new());
    let mut engine = Engine::new(
        Sequencer::new(Arc::clone(&timeline), Arc::clone(&control)),
        ProofreadingVoice::new(48_000),
        48_000,
    );
    let (mut left, mut right) = (vec![0.0f32; 1024], vec![0.0f32; 1024]);
    let mut muted = TrackMask::NONE;
    muted.set(3, true);
    let mut soloed = TrackMask::NONE;
    soloed.set(5, true);
    soloed.set(6, true);

    // Warm up outside the measurement: the first block after construction is still "start-up".
    control.request_state(TransportState::Playing);
    engine.render(&mut left, &mut right);

    let info = allocation_counter::measure(|| {
        for block in 0..6000usize {
            match block {
                500 => control.request_seek(duration / 3),
                900 => control.request_speed(50),
                1000 => control.request_volume_db(-12),
                2500 => control.request_volume_db(12),
                1200 => control.request_audible(TrackMask::audible(&muted, &TrackMask::NONE)),
                1500 => control.request_audible(TrackMask::audible(&muted, &soloed)),
                1800 => control.request_state(TransportState::Paused),
                2000 => {
                    control.request_seek(duration / 2);
                    control.request_state(TransportState::Playing);
                }
                2300 => control.request_speed(200),
                2400 => control.request_audible(TrackMask::ALL),
                3000 => control.request_state(TransportState::Stopped),
                3100 => control.request_state(TransportState::Playing),
                5000 => control.request_seek(duration - 1_000_000),
                _ => {}
            }
            let size = [64, 256, 512, 1024][block % 4];
            engine.render(&mut left[..size], &mut right[..size]);
        }
    });
    assert_eq!(info.count_total, 0, "{info:?}");
    assert_eq!(control.published().0, TransportState::Ended);
}

#[derive(Debug, Default)]
struct Wire {
    bytes: usize,
}

impl Output for Wire {
    fn message(&mut self, message: ChannelMessage) {
        self.bytes += message.to_bytes().1;
    }
    fn release_all(&mut self) {}
    fn reset(&mut self) {}
}

#[test]
fn port_scheduling_allocates_nothing() {
    let timeline = MidiTimeline::from_bytes(&dense_file(), Limits::DEFAULT).unwrap();
    let control = Arc::new(Control::new());
    let mut scheduler = PortScheduler::new(Sequencer::new(timeline, Arc::clone(&control)));
    let mut wire = Wire::default();
    control.request_state(TransportState::Playing);
    scheduler.poll(0, &mut wire);
    let info = allocation_counter::measure(|| {
        let mut now = 0;
        for step in 0..200_000u32 {
            if step == 5000 {
                control.request_seek(10_000_000);
            }
            now = scheduler.poll(now, &mut wire);
        }
    });
    assert_eq!(info.count_total, 0, "{info:?}");
    assert!(wire.bytes > 100_000);
}
