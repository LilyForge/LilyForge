// SPDX-License-Identifier: MIT OR Apache-2.0

//! The performer and score following against a real LilyPond.
//!
//! Two claims are measured here rather than asserted by reading the Scheme:
//!
//! 1. **The performer changes nothing LilyPond writes.** Every fixture is compiled with and without
//!    it and the MIDI files must be byte-identical.
//! 2. **Following reports what the evidence supports** for each shape the design names: exact notes
//!    in named staves, a grace note, rounded quintuplet ticks, chords and ties, a transposing
//!    instrument, unfolded repeats, a Scheme-built note and an unnamed unison.
//!
//! Gated on an installed LilyPond through `lilyfixtures`; without one each test says so and does
//! nothing. The performer's byte-identity on LilyPond 2.24.4 as well as 2.26.0 was recorded when the
//! format was designed (`docs/MIDI-PLAYBACK.md` §6); CI runs these against its own installation.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use lilyplay::mapping::{Evidence, FollowState, PartialReason, ScoreMapping};
use lilyplay::performance::{self, PerformanceLimits, PERFORMANCE_PATH_ENV_VAR, PERFORMER_SOURCE};
use lilyplay::smf::Limits;
use lilyplay::timeline::MidiTimeline;

struct Compiled {
    midi: Vec<u8>,
    trace: String,
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

/// Compile `name` twice in a scratch directory — plain, then with the performer — and return the
/// instrumented MIDI and trace after checking that the two MIDI files are identical.
fn compile(name: &str) -> Option<Compiled> {
    let toolchain = lilyfixtures::require_lilypond()?;
    let binary = toolchain.binary().as_std_path().to_path_buf();
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join(name);
    std::fs::copy(fixture(name), &source).unwrap();
    let performer = directory.path().join(performance::PERFORMER_FILE_NAME);
    std::fs::write(&performer, PERFORMER_SOURCE).unwrap();
    let stem = name.trim_end_matches(".ly");

    let run = |output: &str, instrumented: bool| {
        let mut command = Command::new(&binary);
        command.current_dir(directory.path()).arg("-s");
        if instrumented {
            command
                .arg(format!("-dinclude-settings={}", performer.display()))
                .env(PERFORMANCE_PATH_ENV_VAR, directory.path().join("trace.txt"));
        }
        let status = lilyfixtures::run_lilypond(command.args(["-o", output, name]))
            .unwrap()
            .status;
        assert!(
            status.success(),
            "{name} did not compile (instrumented: {instrumented})"
        );
        // LilyPond's `midi-extension` defaults to `mid` on Windows and `midi` elsewhere; `lilybuild`
        // discovers either, and so does this.
        ["midi", "mid"]
            .iter()
            .find_map(|extension| {
                std::fs::read(directory.path().join(format!("{output}.{extension}"))).ok()
            })
            .unwrap_or_else(|| panic!("{name} wrote no `{output}.midi` or `{output}.mid`"))
    };
    let plain = run(&format!("{stem}-plain"), false);
    let instrumented = run(stem, true);
    assert!(
        plain == instrumented,
        "{name}: the performer changed the MIDI file on LilyPond {}",
        toolchain.version()
    );
    Some(Compiled {
        midi: instrumented,
        trace: std::fs::read_to_string(directory.path().join("trace.txt")).unwrap(),
    })
}

fn mapping(compiled: &Compiled) -> (std::sync::Arc<MidiTimeline>, ScoreMapping) {
    let timeline = MidiTimeline::from_bytes(&compiled.midi, Limits::DEFAULT).unwrap();
    let trace = performance::read(&compiled.trace, PerformanceLimits::DEFAULT).unwrap();
    assert_eq!(trace.scores, 1);
    let mapping = ScoreMapping::build(&timeline, &trace, 0);
    (timeline, mapping)
}

/// The onset of the note with `key` on `track`, the `nth` time it is struck.
fn onset(mapping: &ScoreMapping, track: u16, key: u8, nth: usize) -> u64 {
    mapping
        .notes()
        .iter()
        .filter(|note| note.track == track && note.key == key)
        .nth(nth)
        .unwrap_or_else(|| panic!("no note {key} #{nth} on track {track}"))
        .on_micros
}

#[test]
fn named_staves_grace_notes_tuplets_chords_ties_and_transposition() {
    let Some(compiled) = compile("following.ly") else {
        return;
    };
    let (timeline, mapping) = mapping(&compiled);
    let (mapped, total) = mapping.coverage();
    assert_eq!(mapped, total, "every note-on maps");
    assert_eq!(
        mapping.overall(),
        FollowState::Partial,
        "the grace note is partial"
    );

    let flute = timeline
        .tracks()
        .iter()
        .position(|t| t.name.as_deref() == Some("fl:"))
        .unwrap() as u16;
    let clarinet = timeline
        .tracks()
        .iter()
        .position(|t| t.name.as_deref() == Some("cl:"))
        .unwrap() as u16;

    // The grace d'' is partial; the notes around it are exact.
    let grace = mapping
        .notes()
        .iter()
        .find(|n| n.track == flute && n.key == 74)
        .unwrap();
    assert_eq!(
        grace.evidence,
        Evidence::Partial {
            reason: PartialReason::Grace
        }
    );
    let second_c = onset(&mapping, flute, 72, 1);
    assert_eq!(mapping.at(second_c).state, FollowState::Exact);

    // The flute's first bar: `c4 \grace d8 c4 \tuplet 5/4 { e16 f g a b } <c e>4 ~ |`.
    let text = std::fs::read_to_string(fixture("following.ly")).unwrap();
    let line = text.lines().position(|l| l.contains("\\tuplet")).unwrap() + 1;
    let flute_line: Vec<char> = text.lines().nth(line - 1).unwrap().chars().collect();
    let column_of = |needle: &str| {
        let needle: Vec<char> = needle.chars().collect();
        flute_line
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
            .unwrap() as u32
    };
    // Every quintuplet note locates to exactly one time, though its tick was rounded.
    let quintuplet_b = mapping.locate("following.ly", line as u32, column_of("b }"));
    assert_eq!(quintuplet_b.state, FollowState::Exact);
    // The tied chord: `e` inside `<c e>` locates to the chord's onset only.
    let chord_e = mapping.locate("following.ly", line as u32, column_of("e>"));
    assert_eq!(chord_e.state, FollowState::Exact);
    assert_eq!(chord_e.times.len(), 1);

    // The clarinet sounds a major second below what is written: `d2` is written D5 and sounds C5.
    assert_eq!(
        mapping
            .notes()
            .iter()
            .find(|n| n.track == clarinet)
            .unwrap()
            .key,
        72
    );
    assert!(mapping
        .notes()
        .iter()
        .filter(|n| n.track == clarinet)
        .all(|n| n.evidence == Evidence::Exact));
}

#[test]
fn an_unfolded_repeat_sounds_one_written_note_twice() {
    let Some(compiled) = compile("unfolded.ly") else {
        return;
    };
    let (_, mapping) = mapping(&compiled);
    assert_eq!(mapping.overall(), FollowState::Exact);
    // `music = \relative c' { \repeat volta 2 { c4 d e f } g1 }` is line 7; `d` sounds twice.
    let text = std::fs::read_to_string(fixture("unfolded.ly")).unwrap();
    let music = text.lines().nth(6).unwrap();
    let d = music.find("d e f").unwrap() as u32;
    let located = mapping.locate("unfolded.ly", 7, d);
    assert_eq!(located.state, FollowState::Ambiguous);
    assert_eq!(located.times.len(), 2);
    // Time to source stays exact at either occurrence.
    assert_eq!(mapping.at(located.times[1]).state, FollowState::Exact);
}

#[test]
fn a_scheme_built_note_maps_to_its_expression() {
    let Some(compiled) = compile("scheme-note.ly") else {
        return;
    };
    let (timeline, mapping) = mapping(&compiled);
    assert_eq!(mapping.coverage().0, 3);
    let text = std::fs::read_to_string(fixture("scheme-note.ly")).unwrap();
    let line = text.lines().position(|l| l.contains("make-music")).unwrap() as u32 + 1;
    let expression = text
        .lines()
        .nth(line as usize - 1)
        .unwrap()
        .find("#(")
        .unwrap() as u32;
    // The trace names the `#(` of the expression: following highlights the expression, and the
    // bridge — which can see that it is Scheme — labels it.
    let located = mapping.locate("scheme-note.ly", line, expression);
    assert_eq!(located.origin.unwrap().character, expression);
    // The second quarter note of the bar.
    let quarter = u64::from(timeline.ppq());
    assert_eq!(located.times, vec![timeline.tempo().micros_at(quarter)]);
}

#[test]
fn an_unnamed_unison_is_ambiguous_until_the_lines_part() {
    let Some(compiled) = compile("unnamed-unison.ly") else {
        return;
    };
    let (timeline, mapping) = mapping(&compiled);
    assert_eq!(mapping.at(0).state, FollowState::Ambiguous);
    // At the second half-note `a'` and `b'` part, and each maps to one origin.
    let second_half = timeline
        .tempo()
        .micros_at(u64::from(timeline.ppq()) * 2 + 1);
    assert_eq!(mapping.at(second_half).state, FollowState::Exact);
    assert_eq!(mapping.overall(), FollowState::Ambiguous);
}
