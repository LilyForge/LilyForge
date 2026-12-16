// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `playback` domain (`docs/MIDI-PLAYBACK.md`): proofreading playback of a build's MIDI
//! artifact, score following, and continuity across rebuilds.
//!
//! Mirrors of `lilyplay`'s own types rather than those types themselves: `lilyplay` is a
//! `domain`-rank crate that knows nothing of JSON Schema, and several answers here combine its facts
//! with the shell's — which build an artifact came from, whether a newer one exists, where an origin
//! is in the editor's own coordinates.
//!
//! # Positions
//!
//! Every source position on this boundary is the editor's: a **0-based line** and a **0-based UTF-16
//! character**, like LSP. The performance trace records 1-based lines and code-point offsets; the
//! bridge converts, reading the file the build compiled.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Which reading of the score a session is playing (ADR-0013).
///
/// A **session** property: it is never persisted into the user's source or manifest, and nothing is
/// interpreted unless the proofreader asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum InterpretationDto {
    /// The MIDI LilyPond writes unaided. The default.
    #[default]
    AsWritten,
    /// The MIDI LilyPond writes with LilyForge's interpretation loaded: articulation, slurs,
    /// ornaments, tremolos, glissandi and fermatas — and **every repeat unfolded**, so what is heard
    /// is longer than what is printed.
    Interpreted,
}

impl InterpretationDto {
    /// The `lilyplay` mode this denotes.
    #[must_use]
    pub const fn into_domain(self) -> lilyplay::mapping::Interpretation {
        match self {
            Self::AsWritten => lilyplay::mapping::Interpretation::AsWritten,
            Self::Interpreted => lilyplay::mapping::Interpretation::Interpreted,
        }
    }

    /// The mirror of a `lilyplay` mode.
    #[must_use]
    pub const fn from_domain(mode: lilyplay::mapping::Interpretation) -> Self {
        match mode {
            lilyplay::mapping::Interpretation::AsWritten => Self::AsWritten,
            lilyplay::mapping::Interpretation::Interpreted => Self::Interpreted,
        }
    }
}

/// What a session's interpretation mode means for the proofreader, in the words the panel shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackInterpretationDto {
    /// The mode this session is playing.
    pub mode: InterpretationDto,
    /// A sentence a proofreader reads, not a tooltip: what this mode is, and — in the interpreted
    /// mode — that repeats are unfolded, so what is heard is longer than what is printed.
    pub notice: String,
    /// Present when the build said something about the interpretation that the panel must repeat:
    /// `articulate.ly` was unavailable, or the interpretation could not be written.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub caveat: Option<String>,
}

/// The two playback backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackBackendDto {
    /// LilyForge's synthesizer on an audio device.
    Synthesizer,
    /// A platform MIDI output port.
    MidiPort,
}

/// One output a machine offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackDeviceDto {
    /// The platform identifier a preference stores.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// The backend that reaches it.
    pub backend: PlaybackBackendDto,
    /// Whether it is the platform default of its kind.
    pub is_default: bool,
}

/// What one backend answered when asked for its outputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackAvailabilityDto {
    /// The backend answered; `devices` may be empty.
    Listed {
        /// The outputs.
        devices: Vec<PlaybackDeviceDto>,
    },
    /// This build of LilyForge has no such backend.
    NotBuilt,
    /// The platform refused.
    Failed {
        /// Its explanation.
        reason: String,
    },
    /// The platform did not answer in time — Windows' MIDI service starting, typically.
    TimedOut,
}

/// `playback/outputs`' answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackOutputsDto {
    /// Audio devices, for the synthesizer.
    pub audio: PlaybackAvailabilityDto,
    /// MIDI output ports.
    pub ports: PlaybackAvailabilityDto,
}

/// Which output to open.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackOutputChoiceDto {
    /// The backend.
    pub backend: PlaybackBackendDto,
    /// The device, by id; absent for the platform default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<String>,
    /// For the synthesizer, a SoundFont 2 file to render with instead of the proofreading voice.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soundfont: Option<String>,
}

/// `playback/open`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackOpenParamsDto {
    /// The build whose MIDI artifact to play, as the build history names it.
    pub build_id: String,
    /// Which MIDI-producing `\score` of that build: `0` for `stem.midi`, `N` for `stem-N.midi`.
    #[serde(default)]
    pub score: u32,
    /// The output. Absent to use the `playback.*` settings — backend, device, SoundFont and
    /// starting speed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<PlaybackOutputChoiceDto>,
}

/// A refusal every session-opening method can answer with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackRefusalDto {
    /// A stable code: `playback.no-build`, `playback.no-artifact`, `playback.unsupported-file`,
    /// `playback.no-output`, `playback.device-not-found`, `playback.output-failed` or
    /// `playback.not-built`.
    pub code: String,
    /// An English explanation.
    pub message: String,
}

/// One track of the artifact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackTrackDto {
    /// Its index, which mute and solo address.
    pub index: u16,
    /// Its name — LilyPond's staff context id and a colon.
    pub name: Option<String>,
    /// Its `midiInstrument`.
    pub instrument: Option<String>,
    /// The 1-based channels it uses.
    pub channels: Vec<u8>,
    /// How many notes it strikes; `0` for the conductor track.
    pub notes: usize,
}

/// The state of score following, for a position, a location or a whole session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum FollowStateDto {
    /// Everything relevant maps to one source origin.
    Exact,
    /// Some of it maps, or maps with a stated limitation.
    Partial,
    /// It maps to more than one origin, or a location sounds at more than one time.
    Ambiguous,
    /// Nothing relevant maps: no trace, or no evidence here.
    Unavailable,
}

/// Whether a session can follow at all, and how completely.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FollowingSummaryDto {
    /// The mapping's overall state.
    pub state: FollowStateDto,
    /// Note-ons paired with a source.
    pub mapped: usize,
    /// Note-ons in the artifact.
    pub total: usize,
    /// Why following is unavailable, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The voice a session renders with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackVoiceDto {
    /// The asset-free proofreading voice.
    Proofreading {
        /// Why a requested SoundFont is not playing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback_reason: Option<String>,
    },
    /// A SoundFont the user supplied.
    SoundFont {
        /// The bank's name.
        name: String,
    },
    /// A MIDI port renders the sound.
    External,
}

/// The output a session plays through.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackActiveOutputDto {
    /// The backend.
    pub backend: PlaybackBackendDto,
    /// The device id.
    pub device_id: String,
    /// The device name.
    pub device_name: String,
    /// The voice.
    pub voice: PlaybackVoiceDto,
    /// The synthesizer's sample rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_rate: Option<u32>,
}

/// Where a transport is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum TransportStateDto {
    /// At the start, silent.
    Stopped,
    /// Advancing.
    Playing,
    /// Held.
    Paused,
    /// Held at the end.
    Ended,
}

/// Why a session no longer represents the current source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "reason",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackStaleDto {
    /// A newer build of the same target finished.
    NewerBuild {
        /// That build.
        build_id: String,
    },
    /// A file the artifact was built from was edited since.
    SourceEdited {
        /// The file.
        path: String,
    },
}

/// Why a session stopped working.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackFaultDto {
    /// The output device was lost.
    DeviceLost,
}

/// Why a pairing is only partially supported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PartialReasonDto {
    /// A grace note.
    Grace,
    /// LilyPond reported no origin.
    NoOrigin,
    /// The origin is a Scheme expression, not a note written in LilyPond syntax.
    Scheme,
}

/// The evidence behind one highlighted origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "kind",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum EvidenceDto {
    /// Key, tick and origin agree.
    Exact,
    /// Supported with a limitation.
    Partial {
        /// Which.
        reason: PartialReasonDto,
    },
    /// One of several equally supported origins.
    Ambiguous,
}

/// A source position, in the editor's coordinates.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SourcePositionDto {
    /// The file, absolute.
    pub path: String,
    /// 0-based line.
    pub line: u32,
    /// 0-based UTF-16 character.
    pub character: u32,
}

/// One origin following highlights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FollowedOriginDto {
    /// Where.
    pub position: SourcePositionDto,
    /// The track whose note it wrote.
    pub track: u16,
    /// The evidence.
    pub evidence: EvidenceDto,
}

/// What following highlights now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FollowingNowDto {
    /// The state at the playhead.
    pub state: FollowStateDto,
    /// The origins of the notes sounding, or of the latest onset in a rest.
    pub origins: Vec<FollowedOriginDto>,
    /// Unmapped notes sounding.
    pub unmapped: usize,
}

/// Everything the transport displays. Published on `playback/state` whenever it changes, at most
/// twenty times a second, and answered by `playback/state`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackStateDto {
    /// The session.
    pub session_id: String,
    /// Where the transport is.
    pub transport: TransportStateDto,
    /// The playhead, in microseconds at the artifact's own tempo.
    pub micros: u64,
    /// The duration.
    pub duration_micros: u64,
    /// The bar, from 1.
    pub bar: u32,
    /// The beat, from 1.
    pub beat: u32,
    /// The time signature in force, `[numerator, denominator]`.
    pub signature: [u8; 2],
    /// Quarter notes per minute at the playhead.
    pub tempo_bpm: f64,
    /// The proofreading speed, in percent.
    pub speed_percent: u32,
    /// The synthesizer's output volume, in decibels. A MIDI port ignores it.
    pub volume_db: i32,
    /// Muted track indices.
    pub muted: Vec<u16>,
    /// Soloed track indices.
    pub soloed: Vec<u16>,
    /// Why the session stopped working, if it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fault: Option<PlaybackFaultDto>,
    /// Audio underruns or late MIDI wake-ups so far.
    pub late_blocks: u64,
    /// Why the artifact no longer represents the source, if it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<PlaybackStaleDto>,
    /// What following highlights.
    pub following: FollowingNowDto,
}

/// An open session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackSessionDto {
    /// The session id every other method takes.
    pub session_id: String,
    /// The build it plays.
    pub build_id: String,
    /// That build's target.
    pub target_id: String,
    /// The MIDI artifact's handle, for the Artifact Manager.
    pub artifact_id: String,
    /// The `\score` played.
    pub score: u32,
    /// How many MIDI files the build wrote.
    pub scores: u32,
    /// The artifact's tracks.
    pub tracks: Vec<PlaybackTrackDto>,
    /// Whether and how completely the session can follow.
    pub following: FollowingSummaryDto,
    /// Which reading of the score is playing, and what that means.
    pub interpretation: PlaybackInterpretationDto,
    /// The output.
    pub output: PlaybackActiveOutputDto,
    /// The state at opening.
    pub state: PlaybackStateDto,
}

/// `playback/open`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackOpenResultDto {
    /// The session is open, stopped at the start.
    Opened {
        /// The session.
        session: Box<PlaybackSessionDto>,
    },
    /// It could not be opened.
    Refused {
        /// Why.
        refusal: PlaybackRefusalDto,
    },
}

/// A transport request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "action",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackActionDto {
    /// Play from the current position.
    Play,
    /// Pause.
    Pause,
    /// Stop and return to the start.
    Stop,
    /// Move the playhead.
    Seek {
        /// Where, in microseconds.
        micros: u64,
    },
    /// Set the proofreading speed.
    Speed {
        /// 25–200.
        percent: u32,
    },
    /// Set the synthesizer's output volume.
    Volume {
        /// Decibels, −30 to +12; clamped.
        db: i32,
    },
    /// Mute or unmute a track.
    Mute {
        /// The track.
        track: u16,
        /// Whether muted.
        muted: bool,
    },
    /// Solo or unsolo a track.
    Solo {
        /// The track.
        track: u16,
        /// Whether soloed.
        soloed: bool,
    },
}

/// `playback/control`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackControlParamsDto {
    /// The session.
    pub session_id: String,
    /// What to do.
    #[serde(flatten)]
    pub action: PlaybackActionDto,
}

/// Parameters naming a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackSessionParamsDto {
    /// The session.
    pub session_id: String,
}

/// `playback/locate`'s parameters: when does the note at a source position sound?
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackLocateParamsDto {
    /// The session.
    pub session_id: String,
    /// The position.
    pub position: SourcePositionDto,
}

/// `playback/locate`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackLocateResultDto {
    /// `exact` for one time, `ambiguous` for several, `partial` for a grace or Scheme note,
    /// `unavailable` for none.
    pub state: FollowStateDto,
    /// The origin that matched: the nearest note written at or before the position on its line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SourcePositionDto>,
    /// Every onset of that note, ascending.
    pub times: Vec<u64>,
}

/// `playback/source-edited`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackSourceEditedParamsDto {
    /// The file whose buffer changed, absolute.
    pub path: String,
}

/// `playback/resume`'s parameters: continue proofreading in a newer build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackResumeParamsDto {
    /// The stale session.
    pub session_id: String,
    /// The newer build.
    pub build_id: String,
    /// The source position of what was sounding when proofreading paused, as the editor tracks it
    /// through the edits since — the anchor the position is remapped by.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<SourcePositionDto>,
}

/// How a resumed session chose its position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum PlaybackRemapDto {
    /// The anchor sounds exactly once in the new artifact.
    Anchor,
    /// The anchor sounds several times; the occurrence nearest the old position was chosen.
    AnchorNearest,
    /// The anchor did not map; the latest verified onset at or before the old position was chosen.
    NearestVerified,
    /// Nothing verified precedes the old position; playback starts at the beginning.
    Start,
}

/// `playback/resume`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(
    tag = "status",
    rename_all = "kebab-case",
    rename_all_fields = "kebab-case"
)]
pub enum PlaybackResumeResultDto {
    /// A new session on the newer build, paused at the remapped position; the old one is closed.
    Resumed {
        /// The new session.
        session: Box<PlaybackSessionDto>,
        /// How its position was chosen.
        remap: PlaybackRemapDto,
    },
    /// The newer build could not be opened; the stale session is unchanged.
    Refused {
        /// Why.
        refusal: PlaybackRefusalDto,
    },
}

/// Published on **`playback/output-refused`** when a changed `playback.*` setting could not reopen
/// the session on the new output. The session goes on playing through the output it had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlaybackOutputRefusedDto {
    /// The session that kept its output.
    pub session_id: String,
    /// Why the new output did not open.
    pub refusal: PlaybackRefusalDto,
}
