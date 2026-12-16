// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use super::*;
use crate::performance::{self, PerformanceLimits};
use crate::smf::{self, Limits};
use crate::testing::{file, TrackBytes};

/// 120 BPM, 96 PPQ: a quarter is 96 ticks and 500 ms.
fn timeline(tracks: &[TrackBytes]) -> MidiTimeline {
    MidiTimeline::from_file(&smf::read(&file(1, 96, tracks), Limits::DEFAULT).unwrap())
}

fn trace(lines: &[&str]) -> Performance {
    let mut text = String::from("lilyforge-performance\t1\nscore\t0\n");
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    performance::read(&text, PerformanceLimits::DEFAULT).unwrap()
}

#[test]
fn exact_notes_follow_their_origins_and_locate_back() {
    let midi = timeline(&[TrackBytes::default()
        .meta_text(0, 0x03, "fl:")
        .note(0, 0, 72, 80)
        .off(96, 0, 72)
        .note(0, 0, 74, 80)
        .off(96, 0, 74)
        .end(0)]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t4\t0\t1\t74\tfl\t-\t4\t13\tscore.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    assert_eq!(mapping.coverage(), (2, 2));
    assert_eq!(mapping.overall(), FollowState::Exact);

    let now = mapping.at(700_000);
    assert_eq!(now.state, FollowState::Exact);
    assert_eq!(now.notes.len(), 1);
    assert_eq!(
        now.notes[0].origins,
        vec![Origin {
            file: 0,
            line: 4,
            character: 13
        }]
    );

    // A click inside `d4` (characters 13–14) finds the note written at 13.
    let located = mapping.locate("score.ly", 4, 14);
    assert_eq!(
        (located.state, located.times),
        (FollowState::Exact, vec![500_000])
    );
    assert_eq!(
        mapping.locate("score.ly", 4, 9).state,
        FollowState::Unavailable
    );
    assert_eq!(
        mapping.locate("other.ly", 4, 13).state,
        FollowState::Unavailable
    );
}

#[test]
fn a_rest_reports_the_latest_onset_and_unmapped_notes_are_never_borrowed() {
    let midi = timeline(&[TrackBytes::default()
        .note(0, 0, 60, 80)
        .off(48, 0, 60)
        // A note the trace does not know: a drum hit, say.
        .raw(48, &[0x99, 38, 100])
        .raw(24, &[0x99, 38, 0])
        .end(0)]);
    let performance = trace(&["note\t0\t0\t1\t0\t1\t60\t-\t-\t1\t0\ta.ly"]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    assert_eq!(mapping.coverage(), (1, 2));
    assert_eq!(mapping.overall(), FollowState::Partial);
    // During the drum hit only an unmapped note sounds, and the mapped note reported is the latest
    // onset, labelled as partial rather than exact.
    let during = mapping.at(550_000);
    assert_eq!(during.unmapped, 1);
    assert_eq!(during.state, FollowState::Partial);
    // In the rest after the first note, before the drum.
    assert_eq!(mapping.at(300_000).state, FollowState::Exact);
}

#[test]
fn unnamed_staves_in_unison_are_ambiguous_and_named_ones_are_not() {
    let unison = |names: [&str; 2]| {
        timeline(&[
            TrackBytes::default()
                .meta_text(0, 0x03, names[0])
                .note(0, 0, 67, 80)
                .off(96, 0, 67)
                .end(0),
            TrackBytes::default()
                .meta_text(0, 0x03, names[1])
                .note(0, 1, 67, 80)
                .off(96, 1, 67)
                .end(0),
        ])
    };
    let traced = |staves: [&str; 2]| {
        trace(&[
            &format!("note\t0\t0\t1\t0\t1\t67\t{}\t-\t2\t4\ts.ly", staves[0]),
            &format!("note\t0\t0\t1\t0\t1\t67\t{}\t-\t3\t4\ts.ly", staves[1]),
        ])
    };

    let named = ScoreMapping::build(&unison(["fl:", "ob:"]), &traced(["fl", "ob"]), 0);
    assert_eq!(named.overall(), FollowState::Exact);
    assert_eq!(
        named.notes()[1].origins,
        vec![Origin {
            file: 0,
            line: 3,
            character: 4
        }]
    );

    let unnamed = ScoreMapping::build(&unison([":", ":"]), &traced(["-", "-"]), 0);
    assert_eq!(unnamed.overall(), FollowState::Ambiguous);
    assert_eq!(unnamed.at(0).state, FollowState::Ambiguous);
    assert_eq!(unnamed.notes()[0].origins.len(), 2);
    assert_eq!(unnamed.notes()[1].evidence, Evidence::Ambiguous);
}

#[test]
fn a_grace_note_is_partial_and_a_repeated_origin_is_ambiguous_to_locate() {
    // LilyPond 2.26's grace placement for `c4 \grace d8 c4` at 384 PPQ: the grace note sounds at
    // tick 340 and the main note at 384. At 96 PPQ the same shape is 85 and 96.
    let midi = timeline(&[TrackBytes::default()
        .note(0, 0, 72, 80)
        .off(85, 0, 72)
        .note(0, 0, 74, 80)
        .off(10, 0, 74)
        .note(1, 0, 72, 80)
        .off(96, 0, 72)
        .end(0)]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t72\t-\t-\t1\t0\tg.ly",
        "note\t0\t1\t4\t-1\t8\t74\t-\t-\t1\t10\tg.ly",
        // The same written note at both moments, as `\unfoldRepeats` reports it.
        "note\t0\t1\t4\t0\t1\t72\t-\t-\t1\t0\tg.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    assert_eq!(mapping.coverage(), (3, 3));
    assert_eq!(
        mapping.notes()[1].evidence,
        Evidence::Partial {
            reason: PartialReason::Grace
        }
    );
    assert_eq!(mapping.overall(), FollowState::Partial);

    let repeated = mapping.locate("g.ly", 1, 0);
    assert_eq!(repeated.state, FollowState::Ambiguous);
    assert_eq!(repeated.times, vec![0, 500_000]);
    assert_eq!(mapping.locate("g.ly", 1, 10).state, FollowState::Partial);

    // The verified moment before the grace note is the start; after it, the main note's onset.
    assert_eq!(mapping.verified_onset_at_or_before(460_000), Some(0));
    assert_eq!(mapping.verified_onset_at_or_before(600_000), Some(500_000));
}

#[test]
fn another_score_or_an_empty_trace_maps_nothing() {
    let midi = timeline(&[TrackBytes::default()
        .note(0, 0, 60, 80)
        .off(96, 0, 60)
        .end(0)]);
    let performance = trace(&["note\t0\t0\t1\t0\t1\t60\t-\t-\t1\t0\ta.ly"]);
    assert_eq!(
        ScoreMapping::build(&midi, &performance, 1).overall(),
        FollowState::Unavailable
    );
    assert_eq!(
        ScoreMapping::build(&midi, &Performance::default(), 0)
            .at(10)
            .state,
        FollowState::Unavailable
    );
}

#[test]
fn a_tied_continuation_consumes_nothing_and_leaves_the_next_attack_exact() {
    // `c2 ~ c2 c2`: three note-events, two note-ons.
    let midi = timeline(&[TrackBytes::default()
        .note(0, 0, 60, 80)
        .off(384, 0, 60)
        .note(0, 0, 60, 80)
        .off(192, 0, 60)
        .end(0)]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t60\t-\t-\t1\t0\tt.ly",
        "note\t0\t1\t2\t0\t1\t60\t-\t-\t1\t5\tt.ly",
        "note\t0\t1\t1\t0\t1\t60\t-\t-\t1\t10\tt.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    assert_eq!(mapping.overall(), FollowState::Exact);
    assert_eq!(mapping.at(2_100_000).notes[0].origins[0].character, 10);
    // The tied continuation has no onset of its own.
    assert_eq!(mapping.locate("t.ly", 1, 5).state, FollowState::Exact);
    assert_eq!(mapping.locate("t.ly", 1, 5).origin.unwrap().character, 0);
}

/// A highlight is budgeted at 100 ms after the mapped position. The bridge samples a session every
/// 50 ms, so `at` has to answer in a small part of the rest — here, against its worst case: a pedal
/// note held under the whole piece, which widens the window `at` scans to every note before the
/// position, over 200,000 notes.
#[test]
fn following_a_pedal_under_two_hundred_thousand_notes_is_inside_the_highlight_budget() {
    const NOTES: u32 = 200_000;
    let mut melody = TrackBytes::default().meta_text(0, 0x03, "vn:");
    let mut lines = vec!["note\t0\t0\t1\t0\t1\t36\tvc\t-\t1\t0\tscore.ly".to_owned()];
    for index in 0..NOTES {
        let key = 60 + (index % 12) as u8;
        melody = melody.note(0, 1, key, 80).off(48, 1, key);
        lines.push(format!(
            "note\t0\t{index}\t8\t0\t1\t{key}\tvn\t-\t{}\t{}\tscore.ly",
            2 + index / 1_000,
            index % 1_000
        ));
    }
    let pedal = TrackBytes::default()
        .meta_text(0, 0x03, "vc:")
        .note(0, 0, 36, 80)
        .off(48 * NOTES, 0, 36)
        .end(0);
    let midi = timeline(&[pedal, melody.end(0)]);
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let mapping = ScoreMapping::build(&midi, &trace(&lines), 0);
    assert_eq!(mapping.coverage(), (NOTES as usize + 1, NOTES as usize + 1));

    let duration = midi.duration_micros();
    // `LILYFORGE_TIMING_BUDGET_SCALE` multiplies the budget on a machine known to be slow; CI sets
    // it for its slower runners. Unset, the shipped bound applies.
    let scale = std::env::var("LILYFORGE_TIMING_BUDGET_SCALE")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .unwrap_or(1);
    let budget =
        std::time::Duration::from_millis(if cfg!(debug_assertions) { 50 } else { 5 }) * scale;
    let mut slowest = std::time::Duration::ZERO;
    for sample in 1..=200u64 {
        let micros = duration / 201 * sample;
        let started = std::time::Instant::now();
        let now = mapping.at(micros);
        slowest = slowest.max(started.elapsed());
        assert_eq!(now.state, FollowState::Exact, "at {micros}");
        assert_eq!(
            now.notes.len(),
            2,
            "the pedal and one melody note at {micros}"
        );
    }
    assert!(
        slowest < budget,
        "slowest `at` took {slowest:?}, over {budget:?}"
    );
}

/// An interpreted performance makes one written note sound many times — a trill, a tremolo, a
/// glissando and its slide — and every one of those runs is **one** place in the source, not
/// several, so locating it is `Exact` rather than `Ambiguous`.
#[test]
fn consecutive_onsets_of_one_origin_are_one_occurrence() {
    // A trill on `c4` written at 4:10, sounding as four alternating note-ons that all carry the
    // written note's origin, followed by an ordinary `d4` written at 4:13.
    let midi = timeline(&[TrackBytes::default()
        .meta_text(0, 0x03, "fl:")
        .note(0, 0, 72, 80)
        .off(24, 0, 72)
        .note(0, 0, 74, 80)
        .off(24, 0, 74)
        .note(0, 0, 72, 80)
        .off(24, 0, 72)
        .note(0, 0, 74, 80)
        .off(24, 0, 74)
        .note(0, 0, 76, 80)
        .off(96, 0, 76)
        .end(0)]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t16\t0\t1\t74\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t8\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t3\t16\t0\t1\t74\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t4\t0\t1\t76\tfl\t-\t4\t13\tscore.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    assert_eq!(mapping.coverage(), (5, 5));

    let trill = mapping.locate("score.ly", 4, 10);
    assert_eq!(
        (trill.state, trill.times.as_slice()),
        (FollowState::Exact, [0].as_slice()),
        "four onsets of one origin, uninterrupted, are one occurrence"
    );
    // The note after it is untouched by the rule.
    let after = mapping.locate("score.ly", 4, 13);
    assert_eq!(
        (after.state, after.times.as_slice()),
        (FollowState::Exact, [500_000].as_slice())
    );
}

/// The two passes of an unfolded repeat stay **two** — they are separated by other origins, and
/// they are genuinely two moments.
#[test]
fn the_two_passes_of_an_unfolded_repeat_stay_two_occurrences() {
    // `\repeat volta 2 { c4 d4 }` unfolded: c d c d, c written at 4:10 and d at 4:13.
    let midi = timeline(&[TrackBytes::default()
        .meta_text(0, 0x03, "fl:")
        .note(0, 0, 72, 80)
        .off(96, 0, 72)
        .note(0, 0, 74, 80)
        .off(96, 0, 74)
        .note(0, 0, 72, 80)
        .off(96, 0, 72)
        .note(0, 0, 74, 80)
        .off(96, 0, 74)
        .end(0)]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t4\t0\t1\t74\tfl\t-\t4\t13\tscore.ly",
        "note\t0\t1\t2\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t3\t4\t0\t1\t74\tfl\t-\t4\t13\tscore.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    let located = mapping.locate("score.ly", 4, 10);
    assert_eq!(
        (located.state, located.times.as_slice()),
        (FollowState::Ambiguous, [0, 1_000_000].as_slice())
    );
}

/// A trill in one staff is still one occurrence when another staff plays under it: the separator
/// the rule looks for is on the note's own track, not anywhere in the file.
#[test]
fn an_accompaniment_in_another_staff_does_not_break_a_run() {
    let midi = timeline(&[
        TrackBytes::default()
            .meta_text(0, 0x03, "fl:")
            .note(0, 0, 72, 80)
            .off(24, 0, 72)
            .note(0, 0, 74, 80)
            .off(24, 0, 74)
            .note(0, 0, 72, 80)
            .off(24, 0, 72)
            .end(0),
        TrackBytes::default()
            .meta_text(0, 0x03, "vc:")
            .note(0, 1, 48, 80)
            .off(24, 1, 48)
            .note(0, 1, 50, 80)
            .off(24, 1, 50)
            .note(0, 1, 52, 80)
            .off(24, 1, 52)
            .end(0),
    ]);
    let performance = trace(&[
        "note\t0\t0\t1\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t0\t1\t0\t1\t48\tvc\t-\t9\t10\tscore.ly",
        "note\t0\t1\t16\t0\t1\t74\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t16\t0\t1\t50\tvc\t-\t9\t13\tscore.ly",
        "note\t0\t1\t8\t0\t1\t72\tfl\t-\t4\t10\tscore.ly",
        "note\t0\t1\t8\t0\t1\t52\tvc\t-\t9\t16\tscore.ly",
    ]);
    let mapping = ScoreMapping::build(&midi, &performance, 0);
    let trill = mapping.locate("score.ly", 4, 10);
    assert_eq!(
        (trill.state, trill.times.as_slice()),
        (FollowState::Exact, [0].as_slice())
    );
    // The cello's own three notes are three separate origins, each located once.
    assert_eq!(mapping.locate("score.ly", 9, 13).times.len(), 1);
}

/// The mode is a plain marker: nothing in this crate interprets anything, and `AsWritten` is what
/// a session gets unless a proofreader asks for the other one.
#[test]
fn the_default_interpretation_is_as_written() {
    assert_eq!(Interpretation::default(), Interpretation::AsWritten);
    assert!(!Interpretation::AsWritten.unfolds_repeats());
    assert!(Interpretation::Interpreted.unfolds_repeats());
}
