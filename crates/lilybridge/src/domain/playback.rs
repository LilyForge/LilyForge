// SPDX-License-Identifier: MIT OR Apache-2.0

//! `playback/*` — proofreading playback of a build's MIDI artifact (`docs/MIDI-PLAYBACK.md`).
//!
//! Thin over `lilyplay`: the SMF reader, the transport, the backends and the evidence-based mapping
//! are that crate's. What lives here is what needs the shell:
//!
//! - **Which artifact.** A session plays one MIDI file of one build in this session's history,
//!   and remembers the build and its target, so it can tell when a newer build of that target makes
//!   it **stale** — and so every later build of that target carries the performance trace, keeping
//!   a rebuild during proofreading followable.
//! - **Editor coordinates.** The trace records LilyPond's positions: 1-based lines, code-point
//!   offsets. The editor speaks LSP's 0-based lines and UTF-16 offsets. The conversion reads the
//!   file the build compiled; a position following reports is where the note was when it was built.
//! - **Scheme origins.** An origin whose first character is `#` or `$` is a Scheme expression that
//!   made the music, not a note written in LilyPond syntax; following labels it
//!   [`PartialReasonDto::Scheme`] rather than exact.
//! - **Publication.** While a session is open a task samples it every 50 ms and publishes
//!   `playback/state` when anything changed: the transport's own timing never waits for it, and the
//!   interface never sees more than twenty updates a second.
//!
//! One session at a time. Opening another closes the first; so does closing the project.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::{Duration, SystemTime};

use lilybuild::request::{BuildProfile, DOptionValue};
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;
use lilyplay::control::TransportState;
use lilyplay::expressive::{
    lilypond_path, settings_including, EXPRESSIVE_FILE_NAME, EXPRESSIVE_SOURCE,
    INTERPRETATION_FAILED_WARNING, MISSING_ARTICULATE_WARNING,
};
use lilyplay::mapping::{Evidence, FollowState, Interpretation, PartialReason, ScoreMapping};
use lilyplay::native::{self, OpenError, OutputRequest, PlaybackSession};
use lilyplay::output::{ActiveVoice, Availability, BackendKind, PlaybackFault};
use lilyplay::performance::{self, PerformanceLimits, PERFORMER_FILE_NAME, PERFORMER_SOURCE};
use lilyplay::slide::{self, SlideReport};
use lilyplay::smf::{self, Limits};
use lilyplay::soundfont::LoadedSoundFont;
use lilyplay::timeline::MidiTimeline;
use serde_json::Value;

use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::build::{ArtifactKindDto, BuildHistoryEntryDto};
use crate::dto::playback::{
    EvidenceDto, FollowStateDto, FollowedOriginDto, FollowingNowDto, FollowingSummaryDto,
    InterpretationDto, PartialReasonDto, PlaybackActionDto, PlaybackActiveOutputDto,
    PlaybackAvailabilityDto, PlaybackBackendDto, PlaybackControlParamsDto, PlaybackDeviceDto,
    PlaybackFaultDto, PlaybackInterpretationDto, PlaybackLocateParamsDto, PlaybackLocateResultDto,
    PlaybackOpenParamsDto, PlaybackOpenResultDto, PlaybackOutputChoiceDto,
    PlaybackOutputRefusedDto, PlaybackOutputsDto, PlaybackRefusalDto, PlaybackRemapDto,
    PlaybackResumeParamsDto, PlaybackResumeResultDto, PlaybackSessionDto, PlaybackSessionParamsDto,
    PlaybackSourceEditedParamsDto, PlaybackStaleDto, PlaybackStateDto, PlaybackTrackDto,
    PlaybackVoiceDto, SourcePositionDto, TransportStateDto,
};
use crate::envelope::BridgeError;
use crate::handlers::{to_value, ShellState};

/// The topic every state change is published on.
pub const STATE_TOPIC: &str = "playback/state";
/// The topic a closed session's id is published on.
pub const CLOSED_TOPIC: &str = "playback/closed";
/// The topic a session is published on when it reopened on another output under the same id.
pub const SESSION_TOPIC: &str = "playback/session";
/// The topic a refused reopening is published on.
pub const OUTPUT_REFUSED_TOPIC: &str = "playback/output-refused";

/// How often an open session is sampled for publication.
const PUBLISH_INTERVAL: Duration = Duration::from_millis(50);
/// How long `playback/outputs` waits for the platform to enumerate.
const INVENTORY_DEADLINE: Duration = Duration::from_secs(5);
/// The name of the settings file that loads `groblens`'s probe together with whatever playback
/// asked for. **Distinct per interpretation mode**, because `lilybuild`'s cache key hashes the
/// command line's fingerprint: two names, two entries, two sets of copied artifacts, and no chance
/// of a plain MIDI being served for an expressive request or the reverse.
const COMBINED_SETTINGS_FILE_NAME: &str = "lilyforge-settings.ly";
/// [`COMBINED_SETTINGS_FILE_NAME`]'s twin for the interpreted mode.
const COMBINED_INTERPRETED_SETTINGS_FILE_NAME: &str = "lilyforge-settings-interpreted.ly";
/// The name of the settings file that loads the performer **and** the interpretation, when no probe
/// is involved. Distinct from both of theirs, for the same cache reason.
const INTERPRETED_TRACE_SETTINGS_FILE_NAME: &str = "lilyforge-interpreted.ly";

/// Register every playback method.
pub fn register_playback_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    macro_rules! route {
        ($method:literal, $handler:path) => {{
            let state = Arc::clone(state);
            dispatcher.register($method, move |params, token| {
                let state = Arc::clone(&state);
                async move { $handler(state, params, token).await }
            });
        }};
    }

    route!("playback/outputs", handle_outputs);
    route!("playback/open", handle_open);
    route!("playback/control", handle_control);
    route!("playback/state", handle_state);
    route!("playback/locate", handle_locate);
    route!("playback/source-edited", handle_source_edited);
    route!("playback/resume", handle_resume);
    route!("playback/close", handle_close);
}

/// This shell's playback state: at most one open session.
#[derive(Debug, Default)]
pub(crate) struct PlaybackState {
    next_id: AtomicU64,
    active: StdMutex<Option<Active>>,
    publisher_running: StdMutex<bool>,
    /// The SoundFont last loaded, keyed by path, size and modification time, so reopening a session
    /// does not read a hundred-megabyte bank again.
    soundfont: StdMutex<Option<CachedSoundFont>>,
}

#[derive(Debug, Clone)]
struct CachedSoundFont {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    font: LoadedSoundFont,
}

/// An open session and everything the shell knows about it.
#[derive(Debug)]
struct Active {
    id: String,
    build_id: String,
    target_id: String,
    artifact_id: String,
    score: u32,
    scores: u32,
    choice: PlaybackOutputChoiceDto,
    session: PlaybackSession,
    mapping: Option<ScoreMapping>,
    mapping_reason: Option<String>,
    sources: SourceText,
    /// Which reading of the score this session plays, read from the build it opened rather than
    /// from what the caller asked for.
    interpretation: Interpretation,
    /// What the build said about the interpretation that the panel must repeat: `articulate.ly`
    /// unavailable, or a pass that raised.
    interpretation_caveat: Option<String>,
    stale: Option<PlaybackStaleDto>,
    /// Whether the output came from the `playback.*` settings rather than from the request, so a
    /// changed setting moves this session to the new output.
    follows_settings: bool,
}

/// Lines of the files a trace names, read once each, and the trace's own spelling of each file
/// mapped to the absolute path the editor uses.
#[derive(Debug, Default)]
struct SourceText {
    root: Option<PathBuf>,
    lines: HashMap<String, Option<Vec<String>>>,
}

impl SourceText {
    fn absolute(&self, file: &str) -> PathBuf {
        let path = Path::new(file);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            self.root
                .as_deref()
                .map_or_else(|| path.to_path_buf(), |root| root.join(path))
        }
    }

    fn line(&mut self, file: &str, line: u32) -> Option<&str> {
        let absolute = self.absolute(file);
        let lines = self.lines.entry(file.to_owned()).or_insert_with(|| {
            std::fs::read_to_string(&absolute)
                .ok()
                .map(|text| text.lines().map(str::to_owned).collect())
        });
        lines
            .as_ref()?
            .get(usize::try_from(line.checked_sub(1)?).ok()?)
            .map(String::as_str)
    }

    /// A trace position (1-based line, code-point offset) in the editor's coordinates.
    fn editor_position(&mut self, file: &str, line: u32, character: u32) -> SourcePositionDto {
        let path = self.absolute(file).to_string_lossy().into_owned();
        let utf16 = self.line(file, line).map_or(character, |text| {
            let units: usize = text
                .chars()
                .take(usize::try_from(character).unwrap_or(usize::MAX))
                .map(char::len_utf16)
                .sum();
            u32::try_from(units).unwrap_or(u32::MAX)
        });
        SourcePositionDto {
            path,
            line: line.saturating_sub(1),
            character: utf16,
        }
    }

    /// An editor position as a trace position.
    fn trace_position(&mut self, file: &str, line: u32, utf16: u32) -> (u32, u32) {
        let line = line.saturating_add(1);
        let character = self.line(file, line).map_or(utf16, |text| {
            let mut units = 0u32;
            let mut points = 0u32;
            for c in text.chars() {
                if units >= utf16 {
                    break;
                }
                units += u32::try_from(c.len_utf16()).unwrap_or(2);
                points += 1;
            }
            points
        });
        (line, character)
    }

    /// Whether the origin is a Scheme expression rather than a note written in LilyPond syntax.
    fn is_scheme(&mut self, file: &str, line: u32, character: u32) -> bool {
        self.line(file, line)
            .and_then(|text| text.chars().nth(usize::try_from(character).ok()?))
            .is_some_and(|c| c == '#' || c == '$')
    }

    /// The trace's spelling of `path`, if the trace names it.
    fn trace_name(&self, mapping: &ScoreMapping, path: &str) -> Option<String> {
        let wanted = canonical(Path::new(path));
        mapping
            .files()
            .iter()
            .find(|file| canonical(&self.absolute(file)) == wanted)
            .cloned()
    }
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn refusal(code: &str, message: impl Into<String>) -> PlaybackRefusalDto {
    PlaybackRefusalDto {
        code: code.to_owned(),
        message: message.into(),
    }
}

fn params<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, BridgeError> {
    serde_json::from_value(value)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))
}

// ---- performer attachment -----------------------------------------------------------------------

/// Whether a build of `target_key` should carry the performance trace: explicitly requested, or a
/// session is proofreading that target.
pub(crate) fn wants_trace(state: &ShellState, target_key: &str, explicit: bool) -> bool {
    explicit
        || state
            .playback
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .is_some_and(|active| active.target_id == target_key)
}

/// Which reading of the score a build of `target_key` should produce: what the request asked for,
/// or — when it asked for nothing — whatever a session is already proofreading that target in.
///
/// The second half is what keeps a save during interpreted proofreading from silently dropping the
/// session back to the written reading, exactly as [`wants_trace`] keeps it followable.
pub(crate) fn wants_interpretation(
    state: &ShellState,
    target_key: &str,
    explicit: Option<Interpretation>,
) -> Interpretation {
    explicit.unwrap_or_else(|| {
        state
            .playback
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .filter(|active| active.target_id == target_key)
            .map_or(Interpretation::AsWritten, |active| active.interpretation)
    })
}

/// `profile` with the performer loaded through `include-settings`, the performer written into
/// `output_dir`. Unchanged, with a warning, when the file cannot be written: a build is never
/// refused for want of a trace.
pub(crate) fn attach_performer(profile: BuildProfile, output_dir: &VfsPath) -> BuildProfile {
    let written = std::fs::create_dir_all(output_dir.as_std_path()).and_then(|()| {
        let path = output_dir.as_std_path().join(PERFORMER_FILE_NAME);
        std::fs::write(&path, PERFORMER_SOURCE).map(|()| path)
    });
    match written {
        Ok(path) => profile.with_option(
            "include-settings",
            DOptionValue::String(lilypond_path(&path)),
        ),
        Err(error) => {
            tracing::warn!(%error, "could not write the playback performer; building without a performance trace");
            profile
        }
    }
}

/// `profile` with the expressive interpretation loaded through `include-settings`, the
/// interpretation written into `output_dir`.
///
/// Composes with [`attach_performer`]: when the profile already loads the performer the two are
/// combined into one settings file, whose **name states the mode**, so the two modes land in
/// distinct cache entries. Unchanged, with a warning, when a file cannot be written: a build is
/// never refused for want of an interpretation, exactly as it is never refused for want of a trace.
pub(crate) fn attach_interpretation(profile: BuildProfile, output_dir: &VfsPath) -> BuildProfile {
    let directory = output_dir.as_std_path();
    let with_trace = loads_performer(&profile);
    let written = std::fs::create_dir_all(directory).and_then(|()| {
        let interpretation = directory.join(EXPRESSIVE_FILE_NAME);
        std::fs::write(&interpretation, EXPRESSIVE_SOURCE)?;
        if !with_trace {
            return Ok(interpretation);
        }
        let combined = directory.join(INTERPRETED_TRACE_SETTINGS_FILE_NAME);
        std::fs::write(
            &combined,
            settings_including(&[
                &lilypond_path(&interpretation),
                &lilypond_path(&directory.join(PERFORMER_FILE_NAME)),
            ]),
        )?;
        Ok(combined)
    });
    match written {
        Ok(path) => profile.with_option(
            "include-settings",
            DOptionValue::String(lilypond_path(&path)),
        ),
        Err(error) => {
            tracing::warn!(%error, "could not write the expressive interpretation; building as written");
            profile
        }
    }
}

/// Whether `profile` loads the performer, directly or through a settings file that includes it.
pub(crate) fn loads_performer(profile: &BuildProfile) -> bool {
    matches!(
        profile.option("include-settings"),
        Some(DOptionValue::String(path))
            if path.ends_with(PERFORMER_FILE_NAME)
                || path.ends_with(INTERPRETED_TRACE_SETTINGS_FILE_NAME)
    )
}

/// Which reading of the score `profile` asks LilyPond for.
pub(crate) fn interpretation_of(profile: &BuildProfile) -> Interpretation {
    match profile.option("include-settings") {
        Some(DOptionValue::String(path))
            if path.ends_with(EXPRESSIVE_FILE_NAME)
                || path.ends_with(INTERPRETED_TRACE_SETTINGS_FILE_NAME) =>
        {
            Interpretation::Interpreted
        }
        _ => Interpretation::AsWritten,
    }
}

/// After `groblens` replaced `include-settings` with its probe, load the probe and whatever
/// playback had asked for through one settings file that includes each. Returns `profile` unchanged
/// when it does not load the probe, or when the combined file cannot be written.
///
/// `previous` is what the request carried **before** `groblens` overwrote `include-settings`, read
/// with [`loads_performer`] and [`interpretation_of`]; it cannot be recovered afterwards. The
/// combined file's name distinguishes the modes.
pub(crate) fn combine_with_probe(
    profile: BuildProfile,
    output_dir: &VfsPath,
    trace: bool,
    interpretation: Interpretation,
) -> BuildProfile {
    let Some(DOptionValue::String(probe)) = profile.option("include-settings").cloned() else {
        return profile;
    };
    let directory = output_dir.as_std_path();
    let performer = directory.join(PERFORMER_FILE_NAME);
    let expressive = directory.join(EXPRESSIVE_FILE_NAME);
    let mut includes = vec![probe];
    // The interpretation first: it replaces the score handlers, and the performer only listens.
    if interpretation == Interpretation::Interpreted {
        includes.push(lilypond_path(&expressive));
    }
    if trace {
        includes.push(lilypond_path(&performer));
    }
    let combined = directory.join(match interpretation {
        Interpretation::AsWritten => COMBINED_SETTINGS_FILE_NAME,
        Interpretation::Interpreted => COMBINED_INTERPRETED_SETTINGS_FILE_NAME,
    });
    let written = (|| {
        if trace {
            std::fs::write(&performer, PERFORMER_SOURCE)?;
        }
        if interpretation == Interpretation::Interpreted {
            std::fs::write(&expressive, EXPRESSIVE_SOURCE)?;
        }
        let refs: Vec<&str> = includes.iter().map(String::as_str).collect();
        std::fs::write(&combined, settings_including(&refs))
    })();
    match written {
        Ok(()) => profile.with_option(
            "include-settings",
            DOptionValue::String(lilypond_path(&combined)),
        ),
        Err(error) => {
            tracing::warn!(%error, "could not combine the probe with LilyForge's playback settings");
            profile
        }
    }
}

// ---- lifecycle hooks from the rest of the shell -------------------------------------------------

/// A build was recorded in history: a newer build of the session's target makes the session stale,
/// and pauses it, once.
pub(crate) fn build_recorded(state: &ShellState, entry: &BuildHistoryEntryDto) {
    let mut guard = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(active) = guard.as_mut() else {
        return;
    };
    let wrote_midi = entry
        .outcome
        .artifacts
        .iter()
        .any(|artifact| artifact.kind == ArtifactKindDto::Midi);
    if active.target_id != entry.target_id || active.build_id == entry.id || !wrote_midi {
        return;
    }
    // A build in the *other* reading of the score is a deliberate change of
    // mode, requested by the proofreader, and the interface reopens the session on it directly. It
    // is never presented as a stale artifact, which would tell the proofreader their score had
    // changed under them when nothing of the sort happened.
    if InterpretationDto::from_domain(active.interpretation) != entry.interpretation {
        return;
    }
    if !matches!(active.stale, Some(PlaybackStaleDto::NewerBuild { .. })) {
        active.session.pause();
    }
    active.stale = Some(PlaybackStaleDto::NewerBuild {
        build_id: entry.id.clone(),
    });
}

/// The application is ending: close any session on this thread, waiting for its output thread
/// within `lilyplay::native::SHUTDOWN_DEADLINE`.
pub(crate) fn close_active_now(state: &ShellState) {
    let taken = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(active) = taken {
        if !active.session.close() {
            tracing::warn!("the playback output did not stop before shutdown");
        }
    }
}

/// The project closed or changed: close any session.
pub(crate) fn close_active(state: &ShellState) {
    let taken = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    if let Some(active) = taken {
        let id = active.id.clone();
        // Joining the output thread can take up to `SHUTDOWN_DEADLINE`; never on this thread.
        std::thread::spawn(move || drop(active));
        state
            .events
            .publish(CLOSED_TOPIC, serde_json::json!({ "session-id": id }));
    }
}

// ---- handlers -----------------------------------------------------------------------------------

fn availability(availability: Availability) -> PlaybackAvailabilityDto {
    match availability {
        Availability::Listed { devices } => PlaybackAvailabilityDto::Listed {
            devices: devices
                .into_iter()
                .map(|device| PlaybackDeviceDto {
                    id: device.id,
                    name: device.name,
                    backend: backend_dto(device.backend),
                    is_default: device.is_default,
                })
                .collect(),
        },
        Availability::NotBuilt => PlaybackAvailabilityDto::NotBuilt,
        Availability::Failed { reason } => PlaybackAvailabilityDto::Failed { reason },
    }
}

const fn backend_dto(backend: BackendKind) -> PlaybackBackendDto {
    match backend {
        BackendKind::Synthesizer => PlaybackBackendDto::Synthesizer,
        BackendKind::MidiPort => PlaybackBackendDto::MidiPort,
    }
}

async fn handle_outputs(
    _state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let listed = tokio::time::timeout(
        INVENTORY_DEADLINE,
        tokio::task::spawn_blocking(native::inventory),
    )
    .await;
    let outputs = match listed {
        Ok(Ok(inventory)) => PlaybackOutputsDto {
            audio: availability(inventory.audio),
            ports: availability(inventory.ports),
        },
        Ok(Err(error)) => {
            let reason = error.to_string();
            PlaybackOutputsDto {
                audio: PlaybackAvailabilityDto::Failed {
                    reason: reason.clone(),
                },
                ports: PlaybackAvailabilityDto::Failed { reason },
            }
        }
        Err(_) => PlaybackOutputsDto {
            audio: PlaybackAvailabilityDto::TimedOut,
            ports: PlaybackAvailabilityDto::TimedOut,
        },
    };
    to_value(&outputs)
}

/// What opening needs from the history, gathered before any blocking work.
struct Artifacts {
    entry: BuildHistoryEntryDto,
    midi: Vec<(String, PathBuf)>,
    performance: Option<PathBuf>,
    root: Option<PathBuf>,
}

async fn artifacts_of(
    state: &Arc<ShellState>,
    build_id: &str,
) -> Result<Artifacts, PlaybackRefusalDto> {
    let entry = state
        .build_history()
        .into_iter()
        .find(|entry| entry.id == build_id)
        .ok_or_else(|| {
            refusal(
                "playback.no-build",
                format!("no build `{build_id}` in this session's history"),
            )
        })?;
    let mut midi = Vec::new();
    let mut performance = None;
    for artifact in &entry.outcome.artifacts {
        let Some(path) = state.artifact_path(&artifact.id) else {
            continue;
        };
        match artifact.kind {
            ArtifactKindDto::Midi => {
                midi.push((artifact.id.clone(), path.as_std_path().to_path_buf()));
            }
            ArtifactKindDto::Performance => performance = Some(path.as_std_path().to_path_buf()),
            _ => {}
        }
    }
    if midi.is_empty() {
        return Err(refusal(
            "playback.no-artifact",
            "this build wrote no MIDI file; add a \\midi block to the \\score to proofread it by ear",
        ));
    }
    let root = state
        .cache
        .lock()
        .await
        .live
        .as_ref()
        .map(|live| live.project.root().as_std_path().to_path_buf());
    Ok(Artifacts {
        entry,
        midi,
        performance,
        root,
    })
}

fn load_soundfont(state: &ShellState, path: &Path) -> Result<LoadedSoundFont, String> {
    let metadata =
        std::fs::metadata(path).map_err(|error| format!("{}: {error}", path.display()))?;
    let (size, modified) = (metadata.len(), metadata.modified().ok());
    let mut cache = state
        .playback
        .soundfont
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(cached) = cache.as_ref() {
        if cached.path == path && cached.size == size && cached.modified == modified {
            return Ok(cached.font.clone());
        }
    }
    let font = LoadedSoundFont::load(path).map_err(|error| error.to_string())?;
    *cache = Some(CachedSoundFont {
        path: path.to_path_buf(),
        size,
        modified,
        font: font.clone(),
    });
    Ok(font)
}

/// Read the artifact and trace, open the output, and assemble an [`Active`]. Blocking.
fn open_blocking(
    state: &ShellState,
    artifacts: Artifacts,
    score: u32,
    choice: PlaybackOutputChoiceDto,
    id: String,
) -> Result<Active, PlaybackRefusalDto> {
    let scores = u32::try_from(artifacts.midi.len()).unwrap_or(u32::MAX);
    let Some((artifact_id, midi_path)) = artifacts
        .midi
        .get(usize::try_from(score).unwrap_or(usize::MAX))
        .cloned()
    else {
        return Err(refusal(
            "playback.no-artifact",
            format!("the build wrote {scores} MIDI file(s); there is no score {score}"),
        ));
    };
    let bytes = std::fs::read(&midi_path).map_err(|error| {
        refusal(
            "playback.no-artifact",
            format!("{}: {error}", midi_path.display()),
        )
    })?;
    let file = smf::read(&bytes, Limits::DEFAULT)
        .map_err(|error| refusal("playback.unsupported-file", error.to_string()))?;
    let interpretation = artifacts.entry.interpretation.into_domain();

    let trace = match &artifacts.performance {
        None => Err("this build carried no performance trace; rebuild with following to highlight the source".to_owned()),
        Some(path) => std::fs::read_to_string(path)
            .map_err(|error| error.to_string())
            .and_then(|text| performance::read(&text, PerformanceLimits::DEFAULT).map_err(|error| error.to_string()))
            .map_err(|reason| format!("the performance trace could not be read: {reason}")),
    };
    // ADR-0013, amended: the one rewrite playback makes. The interpretation writes a glissando as a
    // chromatic run and marks it in the trace; it sounds as the written note bending into the target.
    let slides = match (&trace, interpretation) {
        (Ok(trace), Interpretation::Interpreted) => {
            let (rendered, report) = slide::render(&file, trace, score);
            if report != SlideReport::default() {
                tracing::debug!(?report, "glissandi rendered as continuous bends");
            }
            Some((rendered, report))
        }
        _ => None,
    };
    let slide_caveat = slide_caveat(
        interpretation,
        trace.is_ok(),
        slides.as_ref().map(|(_, report)| *report),
    );
    let timeline = Arc::new(MidiTimeline::from_file(
        slides.as_ref().map_or(&file, |(rendered, _)| rendered),
    ));

    let (mapping, mapping_reason) = match trace {
        Ok(trace) => (Some(ScoreMapping::build(&timeline, &trace, score)), None),
        Err(reason) => (None, Some(reason)),
    };

    let (soundfont, soundfont_problem) = match &choice.soundfont {
        Some(path) if choice.backend == PlaybackBackendDto::Synthesizer => {
            match load_soundfont(state, Path::new(path)) {
                Ok(font) => (Some(font), None),
                Err(problem) => (None, Some(problem)),
            }
        }
        _ => (None, None),
    };
    let request = OutputRequest {
        backend: match choice.backend {
            PlaybackBackendDto::Synthesizer => BackendKind::Synthesizer,
            PlaybackBackendDto::MidiPort => BackendKind::MidiPort,
        },
        device_id: choice.device_id.clone(),
        soundfont,
        soundfont_problem,
    };
    let session = PlaybackSession::open(timeline, request).map_err(|error| match error {
        OpenError::NoDevice { .. } => refusal("playback.no-output", error.to_string()),
        OpenError::DeviceNotFound { .. } => refusal("playback.device-not-found", error.to_string()),
        OpenError::Stream(_) | OpenError::Port(_) | OpenError::Thread(_) => {
            refusal("playback.output-failed", error.to_string())
        }
    })?;

    let interpretation_caveat = match (interpretation_caveat(&artifacts.entry), slide_caveat) {
        (Some(build), Some(slides)) => Some(format!("{build} {slides}")),
        (build, slides) => build.or(slides),
    };
    Ok(Active {
        id,
        build_id: artifacts.entry.id.clone(),
        target_id: artifacts.entry.target_id.clone(),
        artifact_id,
        score,
        scores,
        choice,
        session,
        mapping,
        mapping_reason,
        sources: SourceText {
            root: artifacts.root,
            lines: HashMap::new(),
        },
        interpretation,
        interpretation_caveat,
        stale: None,
        follows_settings: false,
    })
}

/// What a build said about the interpretation that a proofreader has to be told.
///
/// The two warnings the interpretation writes are recognised by the prefixes
/// `lilyplay::expressive` publishes, among this build's own diagnostics. Anything else it wrote is
/// the score's business, not playback's.
fn interpretation_caveat(entry: &BuildHistoryEntryDto) -> Option<String> {
    if entry.interpretation == InterpretationDto::AsWritten {
        return None;
    }
    entry
        .outcome
        .diagnostics
        .iter()
        .find(|diagnostic| {
            diagnostic.message.contains(MISSING_ARTICULATE_WARNING)
                || diagnostic.message.contains(INTERPRETATION_FAILED_WARNING)
        })
        .map(|diagnostic| diagnostic.message.clone())
}

/// What a proofreader has to be told about how the glissandi of an interpreted session sound: that
/// some keep LilyPond's chromatic run, and why. `None` when every glissando bends, or when the
/// session plays the score as written.
fn slide_caveat(
    interpretation: Interpretation,
    traced: bool,
    report: Option<SlideReport>,
) -> Option<String> {
    if interpretation == Interpretation::AsWritten {
        return None;
    }
    if !traced {
        return Some(
            "Glissandi sound as chromatic runs: this build carried no performance trace, which is \
             what marks a glissando's run."
                .to_owned(),
        );
    }
    match report?.stepped {
        0 => None,
        1 => Some(
            "One glissando sounds as a chromatic run: another note of its staff sounds with it, \
             its channel already bends, or its leap is wider than two octaves."
                .to_owned(),
        ),
        count => Some(format!(
            "{count} glissandi sound as chromatic runs: another note of their staff sounds with \
             them, their channel already bends, or their leap is wider than two octaves."
        )),
    }
}

/// The sentence the panel shows about the mode this session is playing. A sentence a proofreader
/// reads, not a tooltip — and in the interpreted mode it says the thing that matters most, which is
/// that repeats are unfolded.
fn interpretation_dto(active: &Active) -> PlaybackInterpretationDto {
    let notice = match active.interpretation {
        Interpretation::AsWritten => {
            "Playing the MIDI LilyPond writes as the score is written. Articulations sound; slurs, \
             ornaments, tremolos, glissandi and fermatas do not."
        }
        Interpretation::Interpreted => {
            "Playing LilyPond's own interpretation: articulation, slurs, ornaments, tremolos, \
             glissandi and fermatas. Repeats are unfolded, so what is heard is longer than what is \
             printed."
        }
    };
    PlaybackInterpretationDto {
        mode: InterpretationDto::from_domain(active.interpretation),
        notice: notice.to_owned(),
        caveat: active.interpretation_caveat.clone(),
    }
}

fn evidence_dto(evidence: Evidence, scheme: bool) -> EvidenceDto {
    match evidence {
        Evidence::Exact if scheme => EvidenceDto::Partial {
            reason: PartialReasonDto::Scheme,
        },
        Evidence::Exact => EvidenceDto::Exact,
        Evidence::Partial { reason } => EvidenceDto::Partial {
            reason: match reason {
                PartialReason::Grace => PartialReasonDto::Grace,
                PartialReason::NoOrigin => PartialReasonDto::NoOrigin,
            },
        },
        Evidence::Ambiguous => EvidenceDto::Ambiguous,
    }
}

const fn follow_dto(state: FollowState) -> FollowStateDto {
    match state {
        FollowState::Exact => FollowStateDto::Exact,
        FollowState::Partial => FollowStateDto::Partial,
        FollowState::Ambiguous => FollowStateDto::Ambiguous,
        FollowState::Unavailable => FollowStateDto::Unavailable,
    }
}

const fn transport_dto(state: TransportState) -> TransportStateDto {
    match state {
        TransportState::Stopped => TransportStateDto::Stopped,
        TransportState::Playing => TransportStateDto::Playing,
        TransportState::Paused => TransportStateDto::Paused,
        TransportState::Ended => TransportStateDto::Ended,
    }
}

fn state_dto(active: &mut Active) -> PlaybackStateDto {
    let snapshot = active.session.snapshot();
    let micros = snapshot.position.micros;
    let following = match &active.mapping {
        None => FollowingNowDto {
            state: FollowStateDto::Unavailable,
            origins: Vec::new(),
            unmapped: 0,
        },
        Some(mapping) => {
            let now = mapping.at(micros);
            let mut state = follow_dto(now.state);
            let mut origins = Vec::new();
            for note in &now.notes {
                for origin in &note.origins {
                    let Some(file) = mapping
                        .files()
                        .get(usize::try_from(origin.file).unwrap_or(usize::MAX))
                    else {
                        continue;
                    };
                    let scheme = active
                        .sources
                        .is_scheme(file, origin.line, origin.character);
                    if scheme && state == FollowStateDto::Exact {
                        state = FollowStateDto::Partial;
                    }
                    origins.push(FollowedOriginDto {
                        position: active.sources.editor_position(
                            file,
                            origin.line,
                            origin.character,
                        ),
                        track: note.track,
                        evidence: evidence_dto(note.evidence, scheme),
                    });
                }
            }
            FollowingNowDto {
                state,
                origins,
                unmapped: now.unmapped,
            }
        }
    };
    let bar_beat = snapshot.position.bar_beat;
    PlaybackStateDto {
        session_id: active.id.clone(),
        transport: transport_dto(snapshot.state),
        micros,
        duration_micros: snapshot.duration_micros,
        bar: bar_beat.bar,
        beat: bar_beat.beat,
        signature: [bar_beat.signature.0, bar_beat.signature.1],
        tempo_bpm: 60_000_000.0 / f64::from(snapshot.position.micros_per_quarter.max(1)),
        speed_percent: snapshot.speed_percent,
        volume_db: snapshot.volume_db,
        muted: snapshot.muted,
        soloed: snapshot.soloed,
        fault: snapshot
            .fault
            .map(|PlaybackFault::DeviceLost| PlaybackFaultDto::DeviceLost),
        late_blocks: snapshot.late_blocks,
        stale: active.stale.clone(),
        following,
    }
}

fn session_dto(active: &mut Active) -> PlaybackSessionDto {
    let timeline = Arc::clone(active.session.timeline());
    let output = active.session.output().clone();
    let (following_state, mapped, total) =
        active
            .mapping
            .as_ref()
            .map_or((FollowStateDto::Unavailable, 0, 0), |mapping| {
                let (mapped, total) = mapping.coverage();
                (follow_dto(mapping.overall()), mapped, total)
            });
    PlaybackSessionDto {
        session_id: active.id.clone(),
        build_id: active.build_id.clone(),
        target_id: active.target_id.clone(),
        artifact_id: active.artifact_id.clone(),
        score: active.score,
        scores: active.scores,
        tracks: timeline
            .tracks()
            .iter()
            .map(|track| PlaybackTrackDto {
                index: track.index,
                name: track.name.clone(),
                instrument: track.instrument.clone(),
                channels: (0..16u8)
                    .filter(|c| track.channels & (1 << c) != 0)
                    .map(|c| c + 1)
                    .collect(),
                notes: track.notes,
            })
            .collect(),
        following: FollowingSummaryDto {
            state: following_state,
            mapped,
            total,
            reason: active.mapping_reason.clone(),
        },
        interpretation: interpretation_dto(active),
        output: PlaybackActiveOutputDto {
            backend: backend_dto(output.backend),
            device_id: output.device_id,
            device_name: output.device_name,
            voice: match output.voice {
                ActiveVoice::Proofreading { fallback_reason } => {
                    PlaybackVoiceDto::Proofreading { fallback_reason }
                }
                ActiveVoice::SoundFont { name } => PlaybackVoiceDto::SoundFont { name },
                ActiveVoice::External => PlaybackVoiceDto::External,
            },
            sample_rate: output.sample_rate,
        },
        state: state_dto(active),
    }
}

/// Install `active` as the one session, closing any other, and make sure a publisher runs.
fn install(state: &Arc<ShellState>, mut active: Active) -> Box<PlaybackSessionDto> {
    let session = session_dto(&mut active);
    let previous = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .replace(active);
    if let Some(previous) = previous {
        let id = previous.id.clone();
        std::thread::spawn(move || drop(previous));
        state
            .events
            .publish(CLOSED_TOPIC, serde_json::json!({ "session-id": id }));
    }
    start_publisher(state);
    Box::new(session)
}

fn start_publisher(state: &Arc<ShellState>) {
    {
        let mut running = state
            .playback
            .publisher_running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *running {
            return;
        }
        *running = true;
    }
    // A weak reference: the publisher must not keep the shell alive past its owner, or a closing
    // application would never drop — and so never close — the session it is publishing.
    let weak: Weak<ShellState> = Arc::downgrade(state);
    tokio::spawn(async move {
        let mut last: Option<PlaybackStateDto> = None;
        let mut interval = tokio::time::interval(PUBLISH_INTERVAL);
        loop {
            interval.tick().await;
            let Some(state) = weak.upgrade() else {
                return;
            };
            let dto = {
                let mut guard = state
                    .playback
                    .active
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                guard.as_mut().map(state_dto)
            };
            let Some(dto) = dto else {
                *state
                    .playback
                    .publisher_running
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
                return;
            };
            if last.as_ref() != Some(&dto) {
                state.events.publish(STATE_TOPIC, &dto);
                last = Some(dto);
            }
        }
    });
}

/// What the `playback.*` settings ask a session for.
struct Preferences {
    output: PlaybackOutputChoiceDto,
    speed: u32,
    volume_db: i32,
}

/// The `playback.*` settings as an output choice, a starting speed and a volume.
async fn preferences(state: &Arc<ShellState>) -> Preferences {
    let workspace = crate::handlers::workspace_config_path(state).await;
    let settings = crate::handlers::resolve_workbench(&state.dirs.config_dir, workspace.as_ref())
        .map(|resolution| resolution.all().value.playback.clone())
        .unwrap_or_default();
    Preferences {
        output: PlaybackOutputChoiceDto {
            backend: match settings.backend {
                crate::config::PlaybackBackendPreference::Synthesizer => {
                    PlaybackBackendDto::Synthesizer
                }
                crate::config::PlaybackBackendPreference::MidiPort => PlaybackBackendDto::MidiPort,
            },
            device_id: settings.device,
            soundfont: settings.soundfont,
        },
        speed: settings.speed,
        volume_db: settings.volume,
    }
}

async fn handle_open(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackOpenParamsDto = params(params_value)?;
    let artifacts = match artifacts_of(&state, &params.build_id).await {
        Ok(artifacts) => artifacts,
        Err(refusal) => return to_value(&PlaybackOpenResultDto::Refused { refusal }),
    };
    let (output, preferred) = if let Some(output) = params.output {
        (output, None)
    } else {
        let preferences = preferences(&state).await;
        (preferences.output.clone(), Some(preferences))
    };
    let id = state
        .playback
        .next_id
        .fetch_add(1, Ordering::Relaxed)
        .to_string();
    let blocking_state = Arc::clone(&state);
    let opened = tokio::task::spawn_blocking(move || {
        open_blocking(&blocking_state, artifacts, params.score, output, id)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("playback/open panicked: {error}")))?;
    let result = match opened {
        Ok(mut active) => {
            if let Some(preferences) = preferred {
                active.session.set_speed(preferences.speed);
                active.session.set_volume_db(preferences.volume_db);
                active.follows_settings = true;
            }
            PlaybackOpenResultDto::Opened {
                session: install(&state, active),
            }
        }
        Err(refusal) => PlaybackOpenResultDto::Refused { refusal },
    };
    to_value(&result)
}

/// Run `f` on the named session, or refuse the request.
fn with_session<R>(
    state: &ShellState,
    session_id: &str,
    f: impl FnOnce(&mut Active) -> R,
) -> Result<R, BridgeError> {
    let mut guard = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match guard.as_mut() {
        Some(active) if active.id == session_id => Ok(f(active)),
        _ => Err(BridgeError::invalid_request(format!(
            "no open playback session `{session_id}`"
        ))),
    }
}

#[allow(clippy::unused_async)]
async fn handle_control(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackControlParamsDto = params(params_value)?;
    let dto = with_session(&state, &params.session_id, |active| {
        let session = &mut active.session;
        match params.action {
            PlaybackActionDto::Play => session.play(),
            PlaybackActionDto::Pause => session.pause(),
            PlaybackActionDto::Stop => session.stop(),
            PlaybackActionDto::Seek { micros } => session.seek(micros),
            PlaybackActionDto::Speed { percent } => session.set_speed(percent),
            PlaybackActionDto::Volume { db } => session.set_volume_db(db),
            PlaybackActionDto::Mute { track, muted } => session.set_muted(track, muted),
            PlaybackActionDto::Solo { track, soloed } => session.set_soloed(track, soloed),
        }
        state_dto(active)
    })?;
    to_value(&dto)
}

#[allow(clippy::unused_async)]
async fn handle_state(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackSessionParamsDto = params(params_value)?;
    to_value(&with_session(&state, &params.session_id, state_dto)?)
}

fn locate(active: &mut Active, position: &SourcePositionDto) -> PlaybackLocateResultDto {
    let unavailable = PlaybackLocateResultDto {
        state: FollowStateDto::Unavailable,
        origin: None,
        times: Vec::new(),
    };
    let Some(mapping) = &active.mapping else {
        return unavailable;
    };
    let Some(file) = active.sources.trace_name(mapping, &position.path) else {
        return unavailable;
    };
    let (line, character) = active
        .sources
        .trace_position(&file, position.line, position.character);
    let located = mapping.locate(&file, line, character);
    let Some(origin) = located.origin else {
        return unavailable;
    };
    let mut state = follow_dto(located.state);
    if state == FollowStateDto::Exact
        && active
            .sources
            .is_scheme(&file, origin.line, origin.character)
    {
        state = FollowStateDto::Partial;
    }
    PlaybackLocateResultDto {
        state,
        origin: Some(
            active
                .sources
                .editor_position(&file, origin.line, origin.character),
        ),
        times: located.times,
    }
}

#[allow(clippy::unused_async)]
async fn handle_locate(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackLocateParamsDto = params(params_value)?;
    to_value(&with_session(&state, &params.session_id, |active| {
        locate(active, &params.position)
    })?)
}

#[allow(clippy::unused_async)]
async fn handle_source_edited(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackSourceEditedParamsDto = params(params_value)?;
    let mut guard = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(active) = guard.as_mut() {
        // The files the build compiled that the trace names; without a trace, the edit cannot be
        // tied to this artifact and the session is left as it is until a rebuild says otherwise.
        let edited = active
            .mapping
            .as_ref()
            .and_then(|mapping| active.sources.trace_name(mapping, &params.path))
            .is_some();
        if edited && active.stale.is_none() {
            active.session.pause();
            active.stale = Some(PlaybackStaleDto::SourceEdited { path: params.path });
        }
    }
    to_value(&serde_json::json!({}))
}

async fn handle_resume(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackResumeParamsDto = params(params_value)?;
    // What carries over, read from the stale session before anything changes.
    let (
        choice,
        score,
        old_micros,
        speed,
        volume_db,
        follows_settings,
        muted_names,
        soloed_names,
        anchor,
    ) = with_session(&state, &params.session_id, |active| {
        let snapshot = active.session.snapshot();
        let names = |tracks: &[u16]| -> Vec<String> {
            tracks
                .iter()
                .filter_map(|track| {
                    active
                        .session
                        .timeline()
                        .tracks()
                        .get(usize::from(*track))?
                        .name
                        .clone()
                })
                .collect()
        };
        (
            active.choice.clone(),
            active.score,
            snapshot.position.micros,
            snapshot.speed_percent,
            snapshot.volume_db,
            active.follows_settings,
            names(&snapshot.muted),
            names(&snapshot.soloed),
            params.anchor.clone(),
        )
    })?;

    let artifacts = match artifacts_of(&state, &params.build_id).await {
        Ok(artifacts) => artifacts,
        Err(refusal) => return to_value(&PlaybackResumeResultDto::Refused { refusal }),
    };
    let id = state
        .playback
        .next_id
        .fetch_add(1, Ordering::Relaxed)
        .to_string();
    let blocking_state = Arc::clone(&state);
    let opened = tokio::task::spawn_blocking(move || {
        open_blocking(&blocking_state, artifacts, score, choice, id)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("playback/resume panicked: {error}")))?;
    let mut active = match opened {
        Ok(active) => active,
        Err(refusal) => return to_value(&PlaybackResumeResultDto::Refused { refusal }),
    };

    let (at, remap) = remap(&mut active, anchor.as_ref(), old_micros);
    active.follows_settings = follows_settings;
    let session = &mut active.session;
    session.set_speed(speed);
    session.set_volume_db(volume_db);
    let tracks: Vec<(u16, Option<String>)> = session
        .timeline()
        .tracks()
        .iter()
        .map(|track| (track.index, track.name.clone()))
        .collect();
    for (index, name) in tracks {
        if let Some(name) = name {
            if muted_names.contains(&name) {
                session.set_muted(index, true);
            }
            if soloed_names.contains(&name) {
                session.set_soloed(index, true);
            }
        }
    }
    session.seek(at);
    to_value(&PlaybackResumeResultDto::Resumed {
        session: install(&state, active),
        remap,
    })
}

/// A `playback.*` setting was written: bring the session that follows the settings in line with
/// them now, rather than at the next session.
///
/// The volume is applied in place. A different backend, device or SoundFont reopens the session on
/// the new output under the **same id**, at the same position, with the same transport state,
/// speed, volume, mutes and solos, and publishes it on [`SESSION_TOPIC`]. If the new output cannot
/// open, the session keeps playing through the old one and the refusal is published on
/// [`OUTPUT_REFUSED_TOPIC`] — a setting the user just changed is never silently ignored.
pub(crate) async fn settings_changed(state: &Arc<ShellState>) {
    let preferences = preferences(state).await;
    let snapshot = {
        let guard = state
            .playback
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(active) = guard.as_ref().filter(|active| active.follows_settings) else {
            return;
        };
        active.session.set_volume_db(preferences.volume_db);
        if active.choice == preferences.output {
            return;
        }
        let snapshot = active.session.snapshot();
        (
            active.id.clone(),
            active.build_id.clone(),
            active.score,
            active.stale.clone(),
            snapshot,
        )
    };
    let (id, build_id, score, stale_reason, snapshot) = snapshot;
    let refused = |refusal: PlaybackRefusalDto| {
        state.events.publish(
            OUTPUT_REFUSED_TOPIC,
            &PlaybackOutputRefusedDto {
                session_id: id.clone(),
                refusal,
            },
        );
    };
    let artifacts = match artifacts_of(state, &build_id).await {
        Ok(artifacts) => artifacts,
        Err(refusal) => return refused(refusal),
    };
    let blocking_state = Arc::clone(state);
    let output = preferences.output.clone();
    let reopened_id = id.clone();
    let opened = tokio::task::spawn_blocking(move || {
        open_blocking(&blocking_state, artifacts, score, output, reopened_id)
    })
    .await;
    let mut active = match opened {
        Ok(Ok(active)) => active,
        Ok(Err(refusal)) => return refused(refusal),
        Err(error) => {
            return refused(refusal(
                "playback.output-failed",
                format!("reopening the session panicked: {error}"),
            ))
        }
    };
    active.follows_settings = true;
    active.stale = stale_reason;
    let session = &mut active.session;
    session.set_speed(snapshot.speed_percent);
    session.set_volume_db(preferences.volume_db);
    for track in &snapshot.muted {
        session.set_muted(*track, true);
    }
    for track in &snapshot.soloed {
        session.set_soloed(*track, true);
    }
    match snapshot.state {
        TransportState::Stopped => {}
        TransportState::Playing => {
            session.seek(snapshot.position.micros);
            session.play();
        }
        TransportState::Paused | TransportState::Ended => session.seek(snapshot.position.micros),
    }
    replace(state, active);
}

/// Swap `active` in for the session with the same id, if that session is still the open one, and
/// publish it on [`SESSION_TOPIC`]. A session closed or replaced while the new output was opening
/// wins: the new one is closed instead.
fn replace(state: &Arc<ShellState>, mut active: Active) {
    let dto = session_dto(&mut active);
    let (outgoing, replaced) = {
        let mut guard = state
            .playback
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if guard
            .as_ref()
            .is_some_and(|current| current.id == active.id)
        {
            (guard.replace(active), true)
        } else {
            (Some(active), false)
        }
    };
    if let Some(outgoing) = outgoing {
        std::thread::spawn(move || drop(outgoing));
    }
    if replaced {
        state.events.publish(SESSION_TOPIC, &dto);
    }
}

/// Choose where a resumed session starts: the anchor if it sounds exactly once, the occurrence
/// nearest the old position if it sounds several times, otherwise the latest verified onset at or
/// before the old position, otherwise the start.
fn remap(
    active: &mut Active,
    anchor: Option<&SourcePositionDto>,
    old_micros: u64,
) -> (u64, PlaybackRemapDto) {
    if let Some(anchor) = anchor {
        let located = locate(active, anchor);
        match (located.state, located.times.as_slice()) {
            (FollowStateDto::Exact, [only]) => return (*only, PlaybackRemapDto::Anchor),
            (FollowStateDto::Ambiguous, times) if !times.is_empty() => {
                let nearest = times
                    .iter()
                    .copied()
                    .min_by_key(|time| time.abs_diff(old_micros))
                    .unwrap_or(0);
                return (nearest, PlaybackRemapDto::AnchorNearest);
            }
            _ => {}
        }
    }
    active
        .mapping
        .as_ref()
        .and_then(|mapping| mapping.verified_onset_at_or_before(old_micros))
        .map_or((0, PlaybackRemapDto::Start), |onset| {
            (onset, PlaybackRemapDto::NearestVerified)
        })
}

#[allow(clippy::unused_async)]
async fn handle_close(
    state: Arc<ShellState>,
    params_value: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: PlaybackSessionParamsDto = params(params_value)?;
    let matches = state
        .playback
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|active| active.id == params.session_id);
    if matches {
        close_active(&state);
    }
    to_value(&serde_json::json!({}))
}

#[cfg(test)]
mod tests;
