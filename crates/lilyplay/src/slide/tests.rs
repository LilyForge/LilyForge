// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::fmt::Write as _;

use super::*;
use crate::performance::{self, PerformanceLimits};
use crate::smf::{self, Limits};
use crate::testing::{file, TrackBytes};

/// 96 PPQ, so a quarter is 96 ticks and the moment `n/4` is tick `96 n`.
fn midi(tracks: &[TrackBytes]) -> MidiFile {
    smf::read(&file(1, 96, tracks), Limits::DEFAULT).unwrap()
}

/// A trace of score 0, each note `(quarters, key, staff, slide)`.
fn trace(notes: &[(i64, u8, &str, bool)]) -> Performance {
    let mut text = String::from("lilyforge-performance\t2\nscore\t0\n");
    for (quarters, key, staff, slide) in notes {
        writeln!(
            text,
            "note\t0\t{quarters}\t4\t0\t1\t{key}\t{staff}\t-\t1\t0\ts.ly"
        )
        .unwrap();
        if *slide {
            text.push_str("slide\n");
        }
    }
    performance::read(&text, PerformanceLimits::DEFAULT).unwrap()
}

/// What a track does, as `(tick, message)`.
fn heard(file: &MidiFile, track: usize) -> Vec<(u64, ChannelKind)> {
    file.tracks[track]
        .events
        .iter()
        .filter_map(|event| match event.kind {
            EventKind::Channel(message) => Some((event.tick, message.kind)),
            _ => None,
        })
        .collect()
}

fn note_ons(file: &MidiFile, track: usize) -> Vec<(u64, u8)> {
    heard(file, track)
        .into_iter()
        .filter_map(|(tick, kind)| match kind {
            ChannelKind::NoteOn { key, .. } => Some((tick, key)),
            _ => None,
        })
        .collect()
}

fn bends(file: &MidiFile, track: usize) -> Vec<(u64, u16)> {
    heard(file, track)
        .into_iter()
        .filter_map(|(tick, kind)| match kind {
            ChannelKind::PitchBend { value } => Some((tick, value)),
            _ => None,
        })
        .collect()
}

/// The ramp is the straight line a glissando draws over its written note's whole length: from the
/// written note's onset, at its own pitch, to the target's onset at `full` — every point on the line
/// to within one step of the ramp, the pitch moving one way only, the first point within one step of
/// the onset and the last within one step of `full`.
fn assert_straight(ramp: &[(u64, u16)], onset: u64, target: u64, full: u16) {
    let span = (target - onset) as f64;
    let rise = f64::from(full) - f64::from(BEND_CENTRE);
    let step = rise.abs() / ramp.len() as f64 + 1.0;
    assert!(
        ramp.len() > 16,
        "a continuous slide, not a few steps: {ramp:?}"
    );
    assert!(ramp
        .windows(2)
        .all(|pair| pair[0].0 <= pair[1].0 && (pair[1].1 > pair[0].1) == (rise > 0.0)));
    for (tick, value) in ramp {
        assert!((onset..target).contains(tick), "{tick} outside the note");
        let expected = f64::from(BEND_CENTRE) + rise * (tick - onset) as f64 / span;
        assert!(
            (f64::from(*value) - expected).abs() <= step,
            "{value} at {tick} is off the line ({expected})"
        );
    }
    assert!(ramp[0].0 - onset <= (span / ramp.len() as f64).ceil() as u64);
    assert!((f64::from(full) - f64::from(ramp[ramp.len() - 1].1)).abs() <= step);
}

/// `g4 \glissando a4` as the interpretation writes it: the written note for half its length, one
/// chromatic step for the other half, then the target.
fn g_to_a() -> (MidiFile, Performance) {
    let file = midi(&[TrackBytes::default()
        .meta_text(0, 0x03, "s:")
        .note(0, 0, 67, 90)
        .off(96, 0, 67)
        .note(0, 0, 68, 90)
        .off(96, 0, 68)
        .note(0, 0, 69, 90)
        .off(192, 0, 69)
        .end(0)]);
    let performance = trace(&[(0, 67, "s", false), (1, 68, "s", true), (2, 69, "s", false)]);
    (file, performance)
}

/// The user's case: a glissando between neighbouring tones sounds the written note, bending
/// through the semitone between, and then the target — never the semitone as a note of its own.
#[test]
fn a_run_becomes_the_written_note_bending_into_the_target() {
    let (file, performance) = g_to_a();
    let (rendered, report) = render(&file, &performance, 0);
    assert_eq!(
        report,
        SlideReport {
            rendered: 1,
            stepped: 0
        }
    );
    assert_eq!(note_ons(&rendered, 0), vec![(0, 67), (192, 69)]);

    // The glissando lasts the written note's whole length: the bend leaves G at its onset and
    // rises in a straight line to A as A sounds. The default range of two semitones is exactly the
    // leap, so no range is set.
    let bends = bends(&rendered, 0);
    let (ramp, reset) = bends.split_at(bends.len() - 1);
    assert_straight(ramp, 0, 192, 16383);
    assert_eq!(reset, [(192, BEND_CENTRE)]);
    assert!(!heard(&rendered, 0)
        .iter()
        .any(|(_, kind)| matches!(kind, ChannelKind::Controller { .. })));

    // At the target's onset, in this order: the written note released, the bend restored, the
    // target struck — so the target sounds at its own pitch.
    let at_target: Vec<ChannelKind> = heard(&rendered, 0)
        .into_iter()
        .filter(|(tick, _)| *tick == 192)
        .map(|(_, kind)| kind)
        .collect();
    assert_eq!(
        at_target,
        vec![
            ChannelKind::NoteOff {
                key: 67,
                velocity: 64
            },
            ChannelKind::PitchBend { value: BEND_CENTRE },
            ChannelKind::NoteOn {
                key: 69,
                velocity: 90
            },
        ]
    );
    // And the result is a file the timeline plays.
    let timeline = crate::timeline::MidiTimeline::from_file(&rendered);
    assert_eq!(timeline.tracks()[0].notes, 2);
}

/// A leap wider than the default range sets registered parameter 0 before the written note and
/// restores the default after the target's onset.
#[test]
fn a_wide_leap_sets_the_bend_range_and_restores_it() {
    let file = midi(&[TrackBytes::default()
        .meta_text(0, 0x03, "s:")
        .note(0, 0, 60, 90)
        .off(96, 0, 60)
        .note(0, 0, 64, 90)
        .off(32, 0, 64)
        .note(0, 0, 68, 90)
        .off(32, 0, 68)
        .note(0, 0, 70, 90)
        .off(32, 0, 70)
        .note(0, 0, 72, 90)
        .off(96, 0, 72)
        .end(0)]);
    // The steps' moments: 1/4, 1/3 and 5/12 of a whole note — ticks 96, 128 and 160.
    let mut text = String::from("lilyforge-performance\t2\nscore\t0\n");
    for (num, den, key, slide) in [
        (0, 1, 60, false),
        (1, 4, 64, true),
        (1, 3, 68, true),
        (5, 12, 70, true),
        (1, 2, 72, false),
    ] {
        writeln!(text, "note\t0\t{num}\t{den}\t0\t1\t{key}\ts\t-\t1\t0\ts.ly").unwrap();
        if slide {
            text.push_str("slide\n");
        }
    }
    let performance = performance::read(&text, PerformanceLimits::DEFAULT).unwrap();

    let (rendered, report) = render(&file, &performance, 0);
    assert_eq!(report.rendered, 1);
    assert_eq!(note_ons(&rendered, 0), vec![(0, 60), (192, 72)]);
    let controllers: Vec<(u64, u8, u8)> = heard(&rendered, 0)
        .into_iter()
        .filter_map(|(tick, kind)| match kind {
            ChannelKind::Controller { controller, value } => Some((tick, controller, value)),
            _ => None,
        })
        .collect();
    assert_eq!(
        controllers,
        vec![
            (0, 101, 0),
            (0, 100, 0),
            (0, 6, 12),
            (0, 38, 0),
            (0, 101, 127),
            (0, 100, 127),
            (192, 101, 0),
            (192, 100, 0),
            (192, 6, 2),
            (192, 38, 0),
            (192, 101, 127),
            (192, 100, 127),
        ]
    );
    // An octave at a range of twelve: the ramp climbs to the top of the wheel.
    let bends = bends(&rendered, 0);
    let (ramp, reset) = bends.split_at(bends.len() - 1);
    assert_straight(ramp, 0, 192, 16383);
    assert_eq!(reset, [(192, BEND_CENTRE)]);
}

/// A second voice on the same channel sounding across the slide would bend with it, so the run is
/// left exactly as LilyPond wrote it.
#[test]
fn a_run_another_note_of_the_channel_would_bend_with_stays_chromatic() {
    let (file, performance) = g_to_a();
    let mut tracks = vec![TrackBytes::default()
        .meta_text(0, 0x03, "s:")
        .note(0, 0, 67, 90)
        .off(96, 0, 67)
        .note(0, 0, 68, 90)
        .off(96, 0, 68)
        .note(0, 0, 69, 90)
        .off(192, 0, 69)
        .end(0)];
    tracks.push(
        TrackBytes::default()
            .meta_text(0, 0x03, "s:2")
            .note(0, 0, 55, 90)
            .off(384, 0, 55)
            .end(0),
    );
    let crowded = midi(&tracks);
    let (rendered, report) = render(&crowded, &performance, 0);
    assert_eq!(
        report,
        SlideReport {
            rendered: 0,
            stepped: 1
        }
    );
    assert_eq!(rendered, crowded);

    // The same voice on a channel of its own does not stand in the way.
    let apart = midi(&[
        TrackBytes::default()
            .meta_text(0, 0x03, "s:")
            .note(0, 0, 67, 90)
            .off(96, 0, 67)
            .note(0, 0, 68, 90)
            .off(96, 0, 68)
            .note(0, 0, 69, 90)
            .off(192, 0, 69)
            .end(0),
        TrackBytes::default()
            .meta_text(0, 0x03, "t:")
            .note(0, 1, 55, 90)
            .off(384, 1, 55)
            .end(0),
    ]);
    assert_eq!(render(&apart, &performance, 0).1.rendered, 1);
    assert_eq!(render(&file, &performance, 0).1.rendered, 1);
}

/// A channel LilyPond already bends in the slide's span — a microtonal note — keeps its run.
#[test]
fn a_run_on_a_channel_that_already_bends_stays_chromatic() {
    let file = midi(&[TrackBytes::default()
        .meta_text(0, 0x03, "s:")
        .raw(0, &[0xE0, 0x00, 0x50])
        .note(0, 0, 67, 90)
        .off(96, 0, 67)
        .note(0, 0, 68, 90)
        .off(96, 0, 68)
        .note(0, 0, 69, 90)
        .off(192, 0, 69)
        .end(0)]);
    let (_, performance) = g_to_a();
    let (rendered, report) = render(&file, &performance, 0);
    assert_eq!(report.stepped, 1);
    assert_eq!(rendered, file);
}

/// A trace with no slide in it — format 1, the written reading, or another score — changes nothing.
#[test]
fn nothing_marked_changes_nothing() {
    let (file, _) = g_to_a();
    let unmarked = trace(&[
        (0, 67, "s", false),
        (1, 68, "s", false),
        (2, 69, "s", false),
    ]);
    assert_eq!(
        render(&file, &unmarked, 0),
        (file.clone(), SlideReport::default())
    );
    let (_, marked) = g_to_a();
    assert_eq!(render(&file, &marked, 1), (file, SlideReport::default()));
}

/// `a2\glissando bes2` as the interpretation writes a semitone: the written note held for its
/// whole length — the copy tied to it has no note-on — and the copy marked in the trace. Playback
/// bends over the whole written note into the target, as it does any glissando.
#[test]
fn a_tied_semitone_bends_over_its_whole_note() {
    let file = midi(&[TrackBytes::default()
        .meta_text(0, 0x03, "s:")
        .note(0, 0, 69, 90)
        .off(192, 0, 69)
        .note(0, 0, 70, 90)
        .off(192, 0, 70)
        .end(0)]);
    let performance = trace(&[(0, 69, "s", false), (1, 69, "s", true), (2, 70, "s", false)]);
    let (rendered, report) = render(&file, &performance, 0);
    assert_eq!(
        report,
        SlideReport {
            rendered: 1,
            stepped: 0
        }
    );
    assert_eq!(note_ons(&rendered, 0), vec![(0, 69), (192, 70)]);
    let bends = bends(&rendered, 0);
    let (ramp, reset) = bends.split_at(bends.len() - 1);
    // From A's onset, not the copy's: one semitone of a two-semitone range is half the wheel.
    assert_straight(ramp, 0, 192, BEND_CENTRE + 4096);
    assert_eq!(reset, [(192, BEND_CENTRE)]);

    // A marked copy of another staff's note is not this track's to bend.
    let elsewhere = trace(&[(0, 69, "s", false), (1, 69, "t", true), (2, 70, "s", false)]);
    assert_eq!(render(&file, &elsewhere, 0).1, SlideReport::default());
}
