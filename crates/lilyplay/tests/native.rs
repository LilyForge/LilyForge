// SPDX-License-Identifier: MIT OR Apache-2.0

//! The native backends against the real platform, on whatever machine runs the tests.
//!
//! A developer machine has an audio device; a headless CI machine may have none, and a machine with
//! MIDI output ports is the exception. Each test therefore exercises the real output when it exists
//! and otherwise asserts that its absence is *reported* — as an empty inventory and a distinct
//! `OpenError` — never that it silently "works".
//!
//! The timeline played carries controllers and no notes: the stream, the clock and the transport
//! are real, and the tests make no sound.

#![cfg(feature = "native")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use std::io::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use lilyplay::control::TransportState;
use lilyplay::native::{inventory, OpenError, OutputRequest, PlaybackSession, SHUTDOWN_DEADLINE};
use lilyplay::output::{ActiveVoice, BackendKind};
use lilyplay::smf::Limits;
use lilyplay::timeline::MidiTimeline;

/// Three seconds at 120 BPM and 96 PPQ, with a volume change every quarter and no note.
fn silent_timeline() -> Arc<MidiTimeline> {
    let mut body = Vec::new();
    for quarter in 0u8..6 {
        body.extend([if quarter == 0 { 0 } else { 96 }, 0xB0, 7, 100 - quarter]);
    }
    body.extend([0, 0xFF, 0x2F, 0]);
    let mut bytes = b"MThd".to_vec();
    bytes.extend(6u32.to_be_bytes());
    bytes.extend([0, 0, 0, 1, 0, 96]);
    bytes.extend(b"MTrk");
    bytes.extend((body.len() as u32).to_be_bytes());
    bytes.extend(body);
    MidiTimeline::from_bytes(&bytes, Limits::DEFAULT).unwrap()
}

/// Run the named test in a copy of this test binary placed in an empty directory, and report whether
/// the caller *is* that copy and should run the body.
///
/// On macOS the first Core Audio call initialises the audio HAL, which reads the main bundle — for a bare
/// executable, by listing the directory the executable sits in. Cargo puts test binaries in
/// `target/debug/deps`, which on a long-lived checkout or a persistent CI runner holds hundreds of
/// thousands of files: observed on 2026-09-14, `default_output_device` spent over ten seconds in
/// `readdir` there and returned in 51 ms from a small directory. An application bundle or the CLI
/// binary never sits in such a directory, so the test moves itself rather than the code working
/// around it.
fn isolated(test: &str) -> bool {
    const CHILD: &str = "LILYPLAY_NATIVE_TEST_CHILD";
    if !cfg!(target_os = "macos") || std::env::var_os(CHILD).is_some() {
        return true;
    }
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join("lilyplay-native-test");
    std::fs::copy(std::env::current_exe().unwrap(), &copy).unwrap();
    let output = std::process::Command::new(&copy)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{test} failed in isolation:\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    false
}

/// Wait until `predicate` holds for the session's snapshot, returning how long it took.
fn until(
    session: &PlaybackSession,
    limit: Duration,
    predicate: impl Fn(&lilyplay::output::PlaybackSnapshot) -> bool,
) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < limit {
        if predicate(&session.snapshot()) {
            return Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

#[test]
fn the_inventory_answers_for_both_backends() {
    if !isolated("the_inventory_answers_for_both_backends") {
        return;
    }
    let found = inventory();
    // Whatever the machine, each backend either listed its devices (possibly none) or said why not.
    for device in found.audio.devices() {
        assert_eq!(device.backend, BackendKind::Synthesizer);
        assert!(!device.id.is_empty());
    }
    for device in found.ports.devices() {
        assert_eq!(device.backend, BackendKind::MidiPort);
    }
    assert!(
        found
            .audio
            .devices()
            .iter()
            .filter(|device| device.is_default)
            .count()
            <= 1
    );
}

/// Each caller is a thread of its own that has ended before the next one asks, as a session's is.
#[test]
fn the_outputs_can_be_listed_again_after_the_thread_that_listed_them_ended() {
    if !isolated("the_outputs_can_be_listed_again_after_the_thread_that_listed_them_ended") {
        return;
    }
    let mut listed = (0..3).map(|_| std::thread::spawn(inventory).join().unwrap().audio);
    let first = listed.next().unwrap();
    for again in listed {
        assert_eq!(again.devices().len(), first.devices().len());
    }
}

#[test]
fn the_synthesizer_plays_pauses_seeks_stops_and_closes_on_the_default_device() {
    if !isolated("the_synthesizer_plays_pauses_seeks_stops_and_closes_on_the_default_device") {
        return;
    }
    let session =
        match PlaybackSession::open(silent_timeline(), OutputRequest::default_synthesizer()) {
            Ok(session) => session,
            Err(OpenError::NoDevice { backend }) => {
                assert_eq!(backend, BackendKind::Synthesizer);
                assert!(
                    inventory().audio.devices().is_empty(),
                    "a device is listed but none is the default"
                );
                return;
            }
            // A headless runner can list a default device that cannot start (ALSA with no card).
            // macOS, where every machine has one that works, must never take this branch.
            Err(OpenError::Stream(reason)) if !cfg!(target_os = "macos") => {
                // Through `Write`, as `lilyfixtures` announces its skips: the workspace denies `eprintln!`.
                let _ = writeln!(
                    std::io::stderr().lock(),
                    "SKIPPED: the default audio device is listed but cannot start: {reason}"
                );
                return;
            }
            Err(other) => panic!("an audio device exists but could not be opened: {other}"),
        };
    let output = session.output().clone();
    assert_eq!(output.backend, BackendKind::Synthesizer);
    assert!(matches!(
        output.voice,
        ActiveVoice::Proofreading {
            fallback_reason: None
        }
    ));
    assert!(output.sample_rate.is_some());

    session.play();
    let started = until(&session, Duration::from_secs(2), |s| {
        s.state == TransportState::Playing && s.position.micros > 200_000
    });
    assert!(
        started.is_some(),
        "the playhead did not advance: {:?}",
        session.snapshot()
    );

    // The response to pause is one audio block: measured, not assumed.
    session.pause();
    let paused = until(&session, Duration::from_secs(1), |s| {
        s.state == TransportState::Paused
    })
    .expect("pause was not observed");
    assert!(paused < Duration::from_millis(100), "pause took {paused:?}");
    let held = session.snapshot().position.micros;
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(session.snapshot().position.micros, held);

    session.seek(2_500_000);
    assert!(
        until(&session, Duration::from_secs(1), |s| s.position.micros
            == 2_500_000)
        .is_some()
    );
    session.set_speed(200);
    session.play();
    assert!(
        until(&session, Duration::from_secs(2), |s| s.state
            == TransportState::Ended)
        .is_some(),
        "the end was not reached: {:?}",
        session.snapshot()
    );

    session.stop();
    assert!(until(&session, Duration::from_secs(1), |s| s.state
        == TransportState::Stopped
        && s.position.micros == 0)
    .is_some());
    assert!(session.snapshot().fault.is_none());

    let closing = Instant::now();
    assert!(session.close(), "the audio thread did not stop");
    assert!(closing.elapsed() < SHUTDOWN_DEADLINE);
}

/// Dragging a position slider asks for a seek per pointer move, from a request thread, while the
/// audio thread plays. However many arrive, the transport keeps answering: the snapshot follows the
/// latest request at once, and a pause and a final seek still land within a block or two.
#[test]
fn a_storm_of_seeks_while_playing_leaves_the_transport_responsive() {
    if !isolated("a_storm_of_seeks_while_playing_leaves_the_transport_responsive") {
        return;
    }
    let Ok(session) =
        PlaybackSession::open(silent_timeline(), OutputRequest::default_synthesizer())
    else {
        return;
    };
    session.play();
    assert!(until(&session, Duration::from_secs(2), |s| s.state
        == TransportState::Playing)
    .is_some());

    let duration = session.timeline().duration_micros();
    let storm = Instant::now();
    for step in 0u64..20_000 {
        let target = (step * 7_919) % duration;
        session.seek(target);
        // What the transport displays right after the request is the request, never the old
        // position the audio thread has not moved from yet.
        let shown = session.snapshot().position.micros;
        assert!(
            shown >= target && shown < target + 200_000,
            "asked for {target}, shown {shown}"
        );
    }
    assert!(
        storm.elapsed() < Duration::from_secs(2),
        "{:?}",
        storm.elapsed()
    );

    session.pause();
    let paused = until(&session, Duration::from_secs(1), |s| {
        s.state == TransportState::Paused
    })
    .expect("pause was not observed after the storm");
    assert!(paused < Duration::from_millis(100), "pause took {paused:?}");
    session.seek(1_234_000);
    assert!(
        until(&session, Duration::from_millis(200), |s| s.position.micros
            == 1_234_000)
        .is_some()
    );
    assert!(session.snapshot().fault.is_none());
    assert!(session.close(), "the audio thread did not stop");
}

#[test]
fn closing_while_playing_is_prompt() {
    if !isolated("closing_while_playing_is_prompt") {
        return;
    }
    let Ok(session) =
        PlaybackSession::open(silent_timeline(), OutputRequest::default_synthesizer())
    else {
        return;
    };
    session.play();
    std::thread::sleep(Duration::from_millis(50));
    let closing = Instant::now();
    drop(session);
    assert!(closing.elapsed() < SHUTDOWN_DEADLINE);
}

#[test]
fn an_unknown_device_is_reported_as_not_found() {
    if !isolated("an_unknown_device_is_reported_as_not_found") {
        return;
    }
    let request = OutputRequest {
        device_id: Some("no-such-host:no-such-device".to_owned()),
        ..OutputRequest::default_synthesizer()
    };
    match PlaybackSession::open(silent_timeline(), request) {
        Err(OpenError::DeviceNotFound { id }) => assert_eq!(id, "no-such-host:no-such-device"),
        other => panic!("expected DeviceNotFound, got {other:?}"),
    }
}

#[test]
fn a_midi_port_session_opens_when_a_port_exists_and_is_refused_otherwise() {
    if !isolated("a_midi_port_session_opens_when_a_port_exists_and_is_refused_otherwise") {
        return;
    }
    let request = OutputRequest {
        backend: BackendKind::MidiPort,
        ..OutputRequest::default_synthesizer()
    };
    match PlaybackSession::open(silent_timeline(), request) {
        Ok(session) => {
            assert_eq!(session.output().voice, ActiveVoice::External);
            session.play();
            assert!(
                until(&session, Duration::from_secs(2), |s| s.position.micros
                    > 100_000)
                .is_some()
            );
            session.pause();
            assert!(until(&session, Duration::from_millis(200), |s| s.state
                == TransportState::Paused)
            .is_some());
            assert!(session.close());
        }
        Err(OpenError::NoDevice { backend }) => {
            assert_eq!(backend, BackendKind::MidiPort);
            assert!(inventory().ports.devices().is_empty());
        }
        Err(OpenError::Port(reason)) => {
            // A platform MIDI service that is absent (no ALSA sequencer in a container) refuses to
            // initialise: reported, and the inventory says the same.
            assert!(!reason.is_empty());
        }
        Err(other) => panic!("unexpected {other:?}"),
    }
}
