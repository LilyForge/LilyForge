// SPDX-License-Identifier: MIT OR Apache-2.0

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
)]

use std::io::Write as _;
use std::time::Duration;

use super::*;
use crate::bus::EventBus;
use crate::dto::build::{BuildQueueSnapshotDto, BuildRunAcceptedDto};
use crate::envelope::Request;
use crate::handlers::{register_shell_handlers, ShellDirs};

/// The score the end-to-end test proofreads: named staves, a grace note, a quintuplet, a tied chord.
const SCORE: &str = include_str!("../../../../lilyplay/tests/fixtures/following.ly");

struct Harness {
    _directory: tempfile::TempDir,
    project: PathBuf,
    state: Arc<ShellState>,
    dispatcher: Dispatcher,
}

impl Harness {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let root = VfsPath::new(camino::Utf8Path::from_path(directory.path()).unwrap()).unwrap();
        let project = directory.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join("score.ly"), SCORE).unwrap();
        let state = Arc::new(ShellState::new(
            ShellDirs {
                config_dir: root.join("config").unwrap(),
                data_dir: root.join("data").unwrap(),
                cache_dir: root.join("cache").unwrap(),
            },
            Arc::new(EventBus::new(64)),
        ));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        register_playback_handlers(&mut dispatcher, &state);
        Self {
            _directory: directory,
            project,
            state,
            dispatcher,
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, BridgeError> {
        self.dispatcher
            .dispatch(Request::new(method, params))
            .await
            .outcome
            .into_std()
    }

    async fn ok<T: serde::de::DeserializeOwned>(&self, method: &str, params: Value) -> T {
        serde_json::from_value(self.request(method, params).await.unwrap()).unwrap()
    }

    /// Build the project and wait for the build to reach history.
    async fn build(&self, performance_trace: bool) -> BuildHistoryEntryDto {
        self.build_in(performance_trace, None).await
    }

    /// Build the project in a named reading of the score, or in whichever one a session is already
    /// proofreading the target in when `interpretation` is `None`.
    async fn build_in(
        &self,
        performance_trace: bool,
        interpretation: Option<&str>,
    ) -> BuildHistoryEntryDto {
        let mut params = serde_json::json!({
            "trust": true, "performance-trace": performance_trace
        });
        if let Some(mode) = interpretation {
            params["interpretation"] = Value::String(mode.to_owned());
        }
        let accepted: BuildRunAcceptedDto = self.ok("build/run", params).await;
        tokio::time::timeout(Duration::from_secs(120), async {
            loop {
                let snapshot: BuildQueueSnapshotDto = self.ok("build/queue", Value::Null).await;
                if let Some(entry) = snapshot
                    .history
                    .into_iter()
                    .find(|entry| entry.id == accepted.id)
                {
                    return entry;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .expect("the build finished")
    }

    async fn state(&self, session_id: &str) -> PlaybackStateDto {
        self.ok(
            "playback/state",
            serde_json::json!({ "session-id": session_id }),
        )
        .await
    }
}

/// See `crates/lilyplay/tests/native.rs`' function of the same name: on macOS, Core Audio's first
/// call lists the directory the executable sits in, which under `target/debug/deps` can take longer
/// than any output deadline. The test re-runs itself from a copy in an empty directory.
fn isolated(test: &str) -> bool {
    const CHILD: &str = "LILYBRIDGE_PLAYBACK_TEST_CHILD";
    if !cfg!(target_os = "macos") || std::env::var_os(CHILD).is_some() {
        return true;
    }
    let directory = tempfile::tempdir().unwrap();
    let copy = directory.path().join("lilybridge-playback-test");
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

/// Whether `refusal` says this machine has no audio output a test can use: none at all, or — on a
/// headless runner — a default device that lists but cannot start (ALSA with no card). macOS, where
/// every machine has a device that works, never counts a failed start. Said aloud, never silently.
fn no_usable_output(refusal: &PlaybackRefusalDto) -> bool {
    let usable = !(refusal.code == "playback.no-output"
        || (refusal.code == "playback.output-failed" && !cfg!(target_os = "macos")));
    if !usable {
        // Through `Write`, as `lilyfixtures` announces its skips: the workspace denies `eprintln!`.
        let _ = writeln!(
            std::io::stderr().lock(),
            "SKIPPED: no usable audio output ({}): {}",
            refusal.code,
            refusal.message
        );
    }
    !usable
}

#[test]
fn the_performer_is_attached_and_combined_with_the_probe() {
    let directory = tempfile::tempdir().unwrap();
    let output = VfsPath::new(camino::Utf8Path::from_path(directory.path()).unwrap()).unwrap();
    let profile = attach_performer(BuildProfile::default_svg(), &output);
    assert!(loads_performer(&profile));
    assert_eq!(
        std::fs::read_to_string(directory.path().join(PERFORMER_FILE_NAME)).unwrap(),
        PERFORMER_SOURCE
    );

    let probe = directory.path().join("lilyforge-probe.ly");
    let with_probe = profile.with_option(
        "include-settings",
        DOptionValue::String(probe.to_string_lossy().into_owned()),
    );
    let combined = combine_with_probe(with_probe, &output, true, Interpretation::AsWritten);
    let Some(DOptionValue::String(settings)) = combined.option("include-settings") else {
        panic!("no settings include");
    };
    assert!(settings.ends_with(COMBINED_SETTINGS_FILE_NAME));
    let text = std::fs::read_to_string(settings).unwrap();
    // A LilyPond string escapes backslashes, which every Windows path has.
    let quoted = probe.to_string_lossy().replace('\\', "\\\\");
    assert!(text.contains(&format!("\\include \"{quoted}\"")), "{text}");
    assert!(text.contains(PERFORMER_FILE_NAME));
    assert!(!text.contains(EXPRESSIVE_FILE_NAME));
}

/// The interpretation composes with the performer and with the probe, and — because `lilybuild`'s
/// cache key hashes the command line's fingerprint — **the settings file's name states the mode**,
/// so the two readings of one target can never be served for each other.
#[test]
fn the_interpretation_composes_with_the_performer_and_the_probe_under_its_own_name() {
    let directory = tempfile::tempdir().unwrap();
    let output = VfsPath::new(camino::Utf8Path::from_path(directory.path()).unwrap()).unwrap();

    // The interpretation alone: the profile points straight at it.
    let alone = attach_interpretation(BuildProfile::default_svg(), &output);
    assert_eq!(interpretation_of(&alone), Interpretation::Interpreted);
    assert!(!loads_performer(&alone));
    assert_eq!(
        std::fs::read_to_string(directory.path().join(EXPRESSIVE_FILE_NAME)).unwrap(),
        EXPRESSIVE_SOURCE
    );

    // With the trace: one settings file including both, under a name of its own.
    let traced = attach_interpretation(
        attach_performer(BuildProfile::default_svg(), &output),
        &output,
    );
    assert_eq!(interpretation_of(&traced), Interpretation::Interpreted);
    assert!(loads_performer(&traced));
    let Some(DOptionValue::String(settings)) = traced.option("include-settings") else {
        panic!("no settings include");
    };
    assert!(settings.ends_with(INTERPRETED_TRACE_SETTINGS_FILE_NAME));
    let text = std::fs::read_to_string(settings).unwrap();
    assert!(text.contains(EXPRESSIVE_FILE_NAME), "{text}");
    assert!(text.contains(PERFORMER_FILE_NAME), "{text}");

    // And with the probe on top: a combined file whose name is the interpreted one, never the
    // as-written one.
    let probe = directory.path().join("lilyforge-probe.ly");
    let with_probe = traced.with_option(
        "include-settings",
        DOptionValue::String(probe.to_string_lossy().into_owned()),
    );
    let combined = combine_with_probe(with_probe, &output, true, Interpretation::Interpreted);
    let Some(DOptionValue::String(settings)) = combined.option("include-settings") else {
        panic!("no settings include");
    };
    assert!(settings.ends_with(COMBINED_INTERPRETED_SETTINGS_FILE_NAME));
    assert_ne!(
        COMBINED_INTERPRETED_SETTINGS_FILE_NAME,
        COMBINED_SETTINGS_FILE_NAME
    );
    let text = std::fs::read_to_string(settings).unwrap();
    for expected in [
        EXPRESSIVE_FILE_NAME,
        PERFORMER_FILE_NAME,
        "lilyforge-probe.ly",
    ] {
        assert!(text.contains(expected), "{expected} missing from {text}");
    }

    // The four settings-file names a build can carry are four distinct names, which is what puts
    // the two modes in distinct cache entries.
    let names = [
        PERFORMER_FILE_NAME,
        EXPRESSIVE_FILE_NAME,
        INTERPRETED_TRACE_SETTINGS_FILE_NAME,
        COMBINED_SETTINGS_FILE_NAME,
        COMBINED_INTERPRETED_SETTINGS_FILE_NAME,
    ];
    let distinct: std::collections::BTreeSet<&str> = names.iter().copied().collect();
    assert_eq!(distinct.len(), names.len());
}

/// An unwritable output directory leaves the build exactly as it would have been: no mode, a
/// warning, and a build that still succeeds. The same relaxation `attach_performer` has for the
/// trace.
#[test]
fn an_unwritable_directory_leaves_the_build_as_written() {
    let directory = tempfile::tempdir().unwrap();
    // A path whose parent is a *file*, so `create_dir_all` cannot succeed on any platform.
    let blocker = directory.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let output = VfsPath::new(camino::Utf8Path::from_path(&blocker.join("out")).unwrap()).unwrap();
    let profile = attach_interpretation(BuildProfile::default_svg(), &output);
    assert_eq!(interpretation_of(&profile), Interpretation::AsWritten);
    assert!(profile.option("include-settings").is_none());
}

/// ADR-0013, amended: the panel says when a glissando of an interpreted session could not slide,
/// and why — and says nothing about glissandi in the written reading, or when every one slid.
#[test]
fn the_caveat_says_which_glissandi_kept_their_chromatic_run() {
    let report = |rendered, stepped| Some(SlideReport { rendered, stepped });
    assert_eq!(slide_caveat(Interpretation::AsWritten, false, None), None);
    assert_eq!(
        slide_caveat(Interpretation::Interpreted, true, report(3, 0)),
        None
    );
    assert!(slide_caveat(Interpretation::Interpreted, false, None)
        .is_some_and(|caveat| caveat.contains("no performance trace")));
    assert!(
        slide_caveat(Interpretation::Interpreted, true, report(1, 1))
            .is_some_and(|caveat| caveat.starts_with("One glissando sounds as a chromatic run"))
    );
    assert!(
        slide_caveat(Interpretation::Interpreted, true, report(0, 2))
            .is_some_and(|caveat| caveat.starts_with("2 glissandi sound as chromatic runs"))
    );
}

#[test]
fn editor_positions_convert_through_utf16_and_code_points() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("é.ly");
    // `𝄞` is one code point and two UTF-16 units.
    std::fs::write(
        &file,
        "\\version \"2.24.0\"\n\\markup \"𝄞\" c'4 #(make-music 'NoteEvent)\n",
    )
    .unwrap();
    let name = file.to_string_lossy().into_owned();
    let mut sources = SourceText::default();
    // The trace's `c'4` is at code point 12 on line 2, which is UTF-16 unit 13.
    let editor = sources.editor_position(&name, 2, 12);
    assert_eq!((editor.line, editor.character), (1, 13));
    assert_eq!(sources.trace_position(&name, 1, 13), (2, 12));
    assert!(!sources.is_scheme(&name, 2, 12));
    assert!(sources.is_scheme(&name, 2, 16));
}

#[tokio::test]
async fn opening_a_build_that_does_not_exist_is_refused_not_failed() {
    let harness = Harness::new();
    let result: PlaybackOpenResultDto = harness
        .ok(
            "playback/open",
            serde_json::json!({ "build-id": "nope", "output": { "backend": "synthesizer" } }),
        )
        .await;
    assert!(matches!(
        result,
        PlaybackOpenResultDto::Refused { refusal } if refusal.code == "playback.no-build"
    ));
    assert!(harness
        .request(
            "playback/control",
            serde_json::json!({ "session-id": "1", "action": "play" })
        )
        .await
        .is_err());
}

/// The whole proofreading loop against a real LilyPond and the real default audio device:
/// build with a trace, open, follow, locate, edit, rebuild, see the session go stale, resume at the
/// remapped note. Nothing is played aloud: every positioning happens while paused.
#[tokio::test(flavor = "multi_thread")]
async fn a_proofreading_session_follows_goes_stale_and_resumes_at_the_remapped_note() {
    if !isolated("domain::playback::tests::a_proofreading_session_follows_goes_stale_and_resumes_at_the_remapped_note") {
        return;
    }
    if lilyfixtures::require_lilypond().is_none() {
        return;
    }
    let harness = Harness::new();
    let _: Value = harness
        .ok(
            "project/open",
            serde_json::json!({ "path": harness.project.to_string_lossy() }),
        )
        .await;

    let first = harness.build(true).await;
    let opened: PlaybackOpenResultDto = harness
        .ok(
            "playback/open",
            serde_json::json!({ "build-id": first.id, "output": { "backend": "synthesizer" } }),
        )
        .await;
    let session = match opened {
        PlaybackOpenResultDto::Opened { session } => session,
        PlaybackOpenResultDto::Refused { refusal } if no_usable_output(&refusal) => return,
        PlaybackOpenResultDto::Refused { refusal } => panic!("refused: {refusal:?}"),
    };
    assert_eq!(session.following.mapped, session.following.total);
    assert_eq!(
        session.following.state,
        FollowStateDto::Partial,
        "the grace note is partial: {:?}",
        session.following.reason
    );
    assert!(session
        .tracks
        .iter()
        .any(|track| track.name.as_deref() == Some("fl:")));

    // Locate the quintuplet's `b`: the editor's 0-based line and UTF-16 column.
    let score_path = std::fs::canonicalize(harness.project.join("score.ly")).unwrap();
    let line = SCORE.lines().position(|l| l.contains("\\tuplet")).unwrap();
    let character = SCORE.lines().nth(line).unwrap().find("b }").unwrap();
    let position = serde_json::json!({
        "path": score_path.to_string_lossy(), "line": line, "character": character
    });
    let located: PlaybackLocateResultDto = harness
        .ok(
            "playback/locate",
            serde_json::json!({ "session-id": session.session_id, "position": position }),
        )
        .await;
    assert_eq!(located.state, FollowStateDto::Exact);
    let at = located.times[0];

    // Seek there while stopped: the session pauses at the note, and following highlights it.
    let _: PlaybackStateDto = harness
        .ok(
            "playback/control",
            serde_json::json!({ "session-id": session.session_id, "action": "seek", "micros": at }),
        )
        .await;
    let state = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let state = harness.state(&session.session_id).await;
            if state.micros == at {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the seek was applied");
    assert_eq!(state.transport, TransportStateDto::Paused);
    assert_eq!(state.following.state, FollowStateDto::Exact);
    // The clarinet's note sounds at the same moment, so the flute's `b` is one of the origins.
    assert!(
        state.following.origins.iter().any(|origin| {
            (
                origin.position.line as usize,
                origin.position.character as usize,
            ) == (line, character)
        }),
        "{:?}",
        state.following.origins
    );

    // Editing a file the build compiled makes the session stale.
    let _: Value = harness
        .ok(
            "playback/source-edited",
            serde_json::json!({ "path": score_path.to_string_lossy() }),
        )
        .await;
    assert!(matches!(
        harness.state(&session.session_id).await.stale,
        Some(PlaybackStaleDto::SourceEdited { .. })
    ));

    // Insert a bar before the flute's line, as the edit the proofreader made, and rebuild without
    // asking for a trace: the session's target carries it anyway.
    let edited = SCORE.replacen("\\relative c'' {\n", "\\relative c'' {\n      r1 |\n", 1);
    std::fs::write(harness.project.join("score.ly"), &edited).unwrap();
    let second = harness.build(false).await;
    assert!(second
        .outcome
        .artifacts
        .iter()
        .any(|artifact| artifact.kind == ArtifactKindDto::Performance));
    assert!(matches!(
        harness.state(&session.session_id).await.stale,
        Some(PlaybackStaleDto::NewerBuild { .. } | PlaybackStaleDto::SourceEdited { .. })
    ));

    // Resume with the anchor the editor tracked through the edit: one line further down.
    let anchor = serde_json::json!({
        "path": score_path.to_string_lossy(), "line": line + 1, "character": character
    });
    let resumed: PlaybackResumeResultDto = harness
        .ok(
            "playback/resume",
            serde_json::json!({ "session-id": session.session_id, "build-id": second.id, "anchor": anchor }),
        )
        .await;
    let PlaybackResumeResultDto::Resumed {
        session: next,
        remap,
    } = resumed
    else {
        panic!("not resumed: {resumed:?}");
    };
    assert_eq!(remap, PlaybackRemapDto::Anchor);
    // The inserted whole-note rest moves the note one bar later.
    let bar = at;
    let resumed_state = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let state = harness.state(&next.session_id).await;
            if state.micros > 0 {
                return state;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the resumed session was positioned");
    assert!(resumed_state.micros > bar);
    assert!(resumed_state.stale.is_none());
    assert!(
        harness
            .request(
                "playback/state",
                serde_json::json!({ "session-id": session.session_id })
            )
            .await
            .is_err(),
        "the stale session was closed"
    );

    let _: Value = harness
        .ok(
            "playback/close",
            serde_json::json!({ "session-id": next.session_id }),
        )
        .await;
}

/// A session opened from the settings follows them while it plays: the volume at once, a different
/// SoundFont by reopening under the same id at the same position, and an output that will not open
/// by keeping the old one and saying why.
#[tokio::test(flavor = "multi_thread")]
async fn a_session_opened_from_the_settings_follows_a_changed_setting() {
    if !isolated(
        "domain::playback::tests::a_session_opened_from_the_settings_follows_a_changed_setting",
    ) {
        return;
    }
    if lilyfixtures::require_lilypond().is_none() {
        return;
    }
    let harness = Harness::new();
    let _: Value = harness
        .ok(
            "project/open",
            serde_json::json!({ "path": harness.project.to_string_lossy() }),
        )
        .await;
    let build = harness.build(false).await;
    let opened: PlaybackOpenResultDto = harness
        .ok("playback/open", serde_json::json!({ "build-id": build.id }))
        .await;
    let session = match opened {
        PlaybackOpenResultDto::Opened { session } => session,
        PlaybackOpenResultDto::Refused { refusal } if no_usable_output(&refusal) => return,
        PlaybackOpenResultDto::Refused { refusal } => panic!("refused: {refusal:?}"),
    };
    let id = session.session_id.clone();
    // One stream per topic: `playback/state` is published every 50 ms, and a stream shared with it
    // could elide the one event this test waits for.
    let mut sessions = harness
        .state
        .events
        .subscribe(crate::bus::TopicFilter::exact(SESSION_TOPIC));
    let mut refusals = harness
        .state
        .events
        .subscribe(crate::bus::TopicFilter::exact(OUTPUT_REFUSED_TOPIC));

    // Positioned while paused, so nothing is heard.
    let _: PlaybackStateDto = harness
        .ok(
            "playback/control",
            serde_json::json!({ "session-id": id, "action": "seek", "micros": 1_000_000 }),
        )
        .await;

    let set = |key: &'static str, value: Value| {
        let harness = &harness;
        async move {
            harness
                .request(
                    "settings/set",
                    serde_json::json!({ "key": key, "value": value }),
                )
                .await
                .unwrap()
        }
    };

    set("playback.volume", serde_json::json!(-9)).await;
    assert_eq!(harness.state(&id).await.volume_db, -9);

    // A SoundFont that cannot be read still reopens the session — on the proofreading voice, with
    // the reason — under the same id, at the same position.
    set("playback.soundfont", serde_json::json!("/no/such/bank.sf2")).await;
    let reopened = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(crate::bus::Delivery::Event(event)) = sessions.recv().await {
                return serde_json::from_value::<PlaybackSessionDto>(event.payload).unwrap();
            }
        }
    })
    .await
    .expect("the session reopened");
    assert_eq!(reopened.session_id, id);
    assert!(matches!(
        &reopened.output.voice,
        PlaybackVoiceDto::Proofreading { fallback_reason: Some(reason) } if reason.contains("bank.sf2")
    ));
    let state = harness.state(&id).await;
    assert_eq!(state.micros, 1_000_000);
    assert_eq!(state.transport, TransportStateDto::Paused);
    assert_eq!(state.volume_db, -9);

    // A device that is not there: the session keeps the output it had, and says why.
    set(
        "playback.device",
        serde_json::json!("no-such-host:no-such-device"),
    )
    .await;
    let refused = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(crate::bus::Delivery::Event(event)) = refusals.recv().await {
                return serde_json::from_value::<PlaybackOutputRefusedDto>(event.payload).unwrap();
            }
        }
    })
    .await
    .expect("the refusal was published");
    assert_eq!(refused.session_id, id);
    assert_eq!(refused.refusal.code, "playback.device-not-found");
    assert_eq!(harness.state(&id).await.micros, 1_000_000);

    let _: Value = harness
        .ok("playback/close", serde_json::json!({ "session-id": id }))
        .await;
}

/// End to end: a session switches between the two readings of one score, keeps its position, is
/// never told its artifact went stale for it — and the second switch back does not run LilyPond
/// again, because the two modes occupy distinct cache entries.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_switches_between_the_two_readings_and_the_switch_back_is_a_cache_hit() {
    if !isolated(
        "domain::playback::tests::a_session_switches_between_the_two_readings_and_the_switch_back_is_a_cache_hit",
    ) {
        return;
    }
    if lilyfixtures::require_lilypond().is_none() {
        return;
    }
    let harness = Harness::new();
    let _: Value = harness
        .ok(
            "project/open",
            serde_json::json!({ "path": harness.project.to_string_lossy() }),
        )
        .await;

    let written = harness.build_in(true, Some("as-written")).await;
    assert_eq!(written.interpretation, InterpretationDto::AsWritten);
    let opened: PlaybackOpenResultDto = harness
        .ok(
            "playback/open",
            serde_json::json!({ "build-id": written.id, "output": { "backend": "synthesizer" } }),
        )
        .await;
    let session = match opened {
        PlaybackOpenResultDto::Opened { session } => session,
        PlaybackOpenResultDto::Refused { refusal } if no_usable_output(&refusal) => return,
        PlaybackOpenResultDto::Refused { refusal } => panic!("refused: {refusal:?}"),
    };
    assert_eq!(session.interpretation.mode, InterpretationDto::AsWritten);
    assert!(
        !session.interpretation.notice.is_empty(),
        "the panel is given a sentence about the mode, not only a flag"
    );

    // Seek somewhere the switch has to preserve, and slow the transport down, so that the reopened
    // session can be checked for both.
    let at = session.state.duration_micros / 4;
    for action in [
        serde_json::json!({ "action": "seek", "micros": at }),
        serde_json::json!({ "action": "speed", "percent": 75 }),
    ] {
        let mut params = serde_json::json!({ "session-id": session.session_id });
        params
            .as_object_mut()
            .unwrap()
            .extend(action.as_object().unwrap().clone());
        let _: PlaybackStateDto = harness.ok("playback/control", params).await;
    }

    // Switch: build the same target interpreted, and reopen on it through the resume path.
    let interpreted = harness.build_in(true, Some("interpreted")).await;
    assert_eq!(interpreted.interpretation, InterpretationDto::Interpreted);
    assert!(
        interpreted
            .outcome
            .artifacts
            .iter()
            .any(|artifact| artifact.kind == ArtifactKindDto::Midi),
        "the interpreted build wrote no MIDI: {:?}",
        interpreted.outcome
    );
    // A build in the other reading is a deliberate change of mode, so the session is never
    // told its artifact is stale for it.
    assert!(
        harness.state(&session.session_id).await.stale.is_none(),
        "a mode change is not a stale artifact"
    );

    let resumed: PlaybackResumeResultDto = harness
        .ok(
            "playback/resume",
            serde_json::json!({
                "session-id": session.session_id, "build-id": interpreted.id
            }),
        )
        .await;
    let PlaybackResumeResultDto::Resumed { session: next, .. } = resumed else {
        panic!("not resumed: {resumed:?}");
    };
    assert_eq!(next.interpretation.mode, InterpretationDto::Interpreted);
    assert!(
        next.interpretation.notice.contains("unfolded"),
        "the interpreted mode says repeats are unfolded: {}",
        next.interpretation.notice
    );
    assert_eq!(
        next.state.speed_percent, 75,
        "the speed carries across the switch"
    );
    assert!(next.state.micros > 0, "and so does the position");
    assert!(next.state.stale.is_none());
    // The two readings are two different performances of one score, so the artifacts differ.
    assert_ne!(next.artifact_id, session.artifact_id);

    // Switching back: the as-written build of the same source is already in the cache, so LilyPond
    // is not run again. The build's own phases are the evidence — a cache hit runs no process, so
    // it reaches no compilation phase.
    let again = harness.build_in(true, Some("as-written")).await;
    assert_eq!(again.interpretation, InterpretationDto::AsWritten);
    assert!(
        again.outcome.phases.is_empty(),
        "the switch back should have been served from the cache, but ran LilyPond: {:?}",
        again.outcome.phases
    );
    assert!(again
        .outcome
        .artifacts
        .iter()
        .any(|artifact| artifact.kind == ArtifactKindDto::Midi));

    let back: PlaybackResumeResultDto = harness
        .ok(
            "playback/resume",
            serde_json::json!({ "session-id": next.session_id, "build-id": again.id }),
        )
        .await;
    let PlaybackResumeResultDto::Resumed { session: last, .. } = back else {
        panic!("not resumed: {back:?}");
    };
    assert_eq!(last.interpretation.mode, InterpretationDto::AsWritten);
    // Neither mode was ever served the other's MIDI: the as-written artifact is the one the first
    // session played.
    assert_eq!(last.artifact_id, session.artifact_id);

    let _: Value = harness
        .ok(
            "playback/close",
            serde_json::json!({ "session-id": last.session_id }),
        )
        .await;
}
