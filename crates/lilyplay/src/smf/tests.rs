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
use crate::testing::{file, TrackBytes};

const LILYPOND_2_26: &[u8] = include_bytes!("../../tests/fixtures/two-staves.midi");

#[test]
fn reads_what_lilypond_writes() {
    let midi = read(LILYPOND_2_26, Limits::DEFAULT).unwrap();
    assert_eq!(midi.format, SmfFormat::MultiTrack);
    assert_eq!(midi.ppq, 384);
    assert_eq!(midi.tracks.len(), 3);

    let conductor = &midi.tracks[0];
    let tempos: Vec<_> = conductor
        .events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Tempo { micros_per_quarter } => Some((event.tick, micros_per_quarter)),
            _ => None,
        })
        .collect();
    // `\tempo 4 = 90` at the start and `\tempo 4 = 120` at the fourth bar's downbeat.
    assert_eq!(tempos, vec![(0, 666_666), (3840, 500_000)]);

    let flute = &midi.tracks[1];
    assert_eq!(flute.name.as_deref(), Some("fl:"));
    assert_eq!(flute.instrument.as_deref(), Some("flute"));
    assert_eq!(flute.end_tick, 5376);
    // The first note and its release, a zero-velocity note-on in the file, normalised.
    assert_eq!(
        flute.events[2..4],
        [
            TrackEvent {
                tick: 0,
                kind: EventKind::Channel(ChannelMessage {
                    channel: 0,
                    kind: ChannelKind::NoteOn {
                        key: 72,
                        velocity: 62
                    }
                })
            },
            TrackEvent {
                tick: 340,
                kind: EventKind::Channel(ChannelMessage {
                    channel: 0,
                    kind: ChannelKind::NoteOff {
                        key: 72,
                        velocity: 64
                    }
                })
            },
        ]
    );
    assert_eq!(midi.tracks[2].name.as_deref(), Some("vc:1"));
}

#[test]
fn running_status_carries_the_previous_status() {
    let track = TrackBytes::default()
        .raw(0, &[0x91, 60, 100])
        .raw(10, &[62, 90])
        .raw(10, &[60, 0])
        .end(0);
    let midi = read(&file(0, 96, &[track]), Limits::DEFAULT).unwrap();
    let kinds: Vec<_> = midi.tracks[0]
        .events
        .iter()
        .map(|event| (event.tick, event.kind))
        .collect();
    assert_eq!(
        kinds,
        vec![
            (
                0,
                EventKind::Channel(ChannelMessage {
                    channel: 1,
                    kind: ChannelKind::NoteOn {
                        key: 60,
                        velocity: 100
                    }
                })
            ),
            (
                10,
                EventKind::Channel(ChannelMessage {
                    channel: 1,
                    kind: ChannelKind::NoteOn {
                        key: 62,
                        velocity: 90
                    }
                })
            ),
            (
                20,
                EventKind::Channel(ChannelMessage {
                    channel: 1,
                    kind: ChannelKind::NoteOff {
                        key: 60,
                        velocity: 64
                    }
                })
            ),
        ]
    );
}

#[test]
fn meta_and_sysex_events_break_running_status() {
    let track = TrackBytes::default()
        .raw(0, &[0x90, 60, 100])
        .raw(0, &[0xF0, 0x02, 0x7E, 0xF7])
        .raw(0, &[62, 90]);
    assert!(matches!(
        read(&file(1, 96, &[track]), Limits::DEFAULT),
        Err(SmfError::Malformed {
            reason: "running status with no preceding status byte",
            ..
        })
    ));
}

#[test]
fn every_channel_message_kind_round_trips_through_to_bytes() {
    let messages = [
        [0x83, 1, 2],
        [0x93, 3, 4],
        [0xA3, 5, 6],
        [0xB3, 7, 8],
        [0xE3, 0x7F, 0x7F],
    ];
    let mut track = TrackBytes::default();
    for message in messages {
        track = track.raw(0, &message);
    }
    track = track.raw(0, &[0xC3, 9]).raw(0, &[0xD3, 10]).end(0);
    let midi = read(&file(0, 96, &[track]), Limits::DEFAULT).unwrap();
    let written: Vec<Vec<u8>> = midi.tracks[0]
        .events
        .iter()
        .map(|event| match event.kind {
            EventKind::Channel(message) => {
                let (bytes, len) = message.to_bytes();
                bytes[..len].to_vec()
            }
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    let mut expected: Vec<Vec<u8>> = messages.iter().map(|m| m.to_vec()).collect();
    expected.push(vec![0xC3, 9]);
    expected.push(vec![0xD3, 10]);
    assert_eq!(written, expected);
    assert_eq!(
        midi.tracks[0].events[4].kind,
        EventKind::Channel(ChannelMessage {
            channel: 3,
            kind: ChannelKind::PitchBend { value: 16383 }
        })
    );
}

#[test]
fn a_track_without_end_of_track_ends_at_its_last_event() {
    let track = TrackBytes::default().note(0, 0, 60, 90).off(480, 0, 60);
    let midi = read(&file(0, 480, &[track]), Limits::DEFAULT).unwrap();
    assert_eq!(midi.tracks[0].end_tick, 480);
}

#[test]
fn unknown_chunks_are_skipped() {
    let mut bytes = file(1, 96, &[]);
    // Declare one track, then insert an unknown chunk before it.
    bytes[11] = 1;
    bytes.extend(b"XFIH");
    bytes.extend(3u32.to_be_bytes());
    bytes.extend([1, 2, 3]);
    let track = file(0, 96, &[TrackBytes::default().note(0, 0, 60, 1).end(0)]);
    bytes.extend(&track[14..]);
    let midi = read(&bytes, Limits::DEFAULT).unwrap();
    assert_eq!(midi.tracks.len(), 1);
    assert_eq!(midi.tracks[0].events.len(), 1);
}

#[test]
fn text_meta_events_after_the_first_are_not_names() {
    let track = TrackBytes::default()
        .meta_text(0, 0x03, "first")
        .meta_text(0, 0x03, "second")
        .meta_text(0, 0x01, "a comment")
        .end(0);
    let midi = read(&file(0, 96, &[track]), Limits::DEFAULT).unwrap();
    assert_eq!(midi.tracks[0].name.as_deref(), Some("first"));
    assert_eq!(midi.skipped_events, 2);
}

#[test]
fn refusals_are_distinct() {
    assert_eq!(read(b"RIFF....", Limits::DEFAULT), Err(SmfError::NotMidi));
    assert_eq!(
        read(&file(2, 96, &[]), Limits::DEFAULT),
        Err(SmfError::Unsupported(Unsupported::Format2))
    );
    assert_eq!(
        read(&file(7, 96, &[]), Limits::DEFAULT),
        Err(SmfError::Unsupported(Unsupported::UnknownFormat(7)))
    );
    assert_eq!(
        read(&file(1, 0xE728, &[]), Limits::DEFAULT),
        Err(SmfError::Unsupported(Unsupported::SmpteDivision))
    );
    assert_eq!(
        read(&file(1, 0, &[]), Limits::DEFAULT),
        Err(SmfError::Unsupported(Unsupported::ZeroDivision))
    );
}

#[test]
fn damage_is_reported_with_its_offset() {
    let whole = file(0, 96, &[TrackBytes::default().note(0, 0, 60, 90).end(0)]);
    assert!(matches!(
        read(&whole[..whole.len() - 2], Limits::DEFAULT),
        Err(SmfError::Truncated { .. })
    ));
    let mut header_only = whole[..14].to_vec();
    header_only[11] = 1;
    assert!(matches!(
        read(&header_only, Limits::DEFAULT),
        Err(SmfError::Truncated { offset: 14 })
    ));
    let long_vlq = TrackBytes::default().raw(0, &[0xFF, 0x01, 0x81, 0x81, 0x81, 0x81]);
    assert!(matches!(
        read(&file(0, 96, &[long_vlq]), Limits::DEFAULT),
        Err(SmfError::Malformed {
            reason: "variable-length quantity longer than four bytes",
            ..
        })
    ));
    let bad_data = TrackBytes::default().raw(0, &[0x90, 0x90, 1]);
    assert!(matches!(
        read(&file(0, 96, &[bad_data]), Limits::DEFAULT),
        Err(SmfError::Malformed {
            reason: "status byte where a data byte was expected",
            ..
        })
    ));
    let zero_tempo = TrackBytes::default().tempo(0, 0);
    assert!(matches!(
        read(&file(0, 96, &[zero_tempo]), Limits::DEFAULT),
        Err(SmfError::Malformed { .. })
    ));
}

#[test]
fn limits_are_enforced_before_memory_grows() {
    let track = TrackBytes::default()
        .note(0, 0, 60, 90)
        .off(1, 0, 60)
        .note(0, 0, 62, 90)
        .end(0);
    let bytes = file(0, 96, &[track]);
    let tight = Limits {
        max_events: 2,
        ..Limits::DEFAULT
    };
    assert_eq!(
        read(&bytes, tight),
        Err(SmfError::TooLarge {
            limit: "events",
            max: 2
        })
    );
    let small = Limits {
        max_bytes: 10,
        ..Limits::DEFAULT
    };
    assert_eq!(
        read(&bytes, small),
        Err(SmfError::TooLarge {
            limit: "bytes",
            max: 10
        })
    );
    let mut many = file(1, 96, &[]);
    many[10..12].copy_from_slice(&300u16.to_be_bytes());
    assert_eq!(
        read(&many, Limits::DEFAULT),
        Err(SmfError::TooLarge {
            limit: "tracks",
            max: 256
        })
    );
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = read(&bytes, Limits::DEFAULT);
    }

    #[test]
    fn arbitrary_track_bodies_never_panic(body in proptest::collection::vec(any::<u8>(), 0..512)) {
        let mut bytes = file(0, 96, &[]);
        bytes[11] = 1;
        bytes.extend(b"MTrk");
        bytes.extend(u32::try_from(body.len()).unwrap().to_be_bytes());
        bytes.extend(body);
        let _ = read(&bytes, Limits::DEFAULT);
    }
}
