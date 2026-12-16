// SPDX-License-Identifier: MIT OR Apache-2.0

//! What an output is, what a machine offers, and what a session reports — without platform code.
//!
//! These types describe the native backends ([`crate::native`], behind the `native` feature) so that
//! the bridge's DTOs, the CLI's JSON and the tests can name them in any build.

use crate::control::TransportState;
use crate::timeline::TimelinePosition;

/// The two kinds of playback output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum BackendKind {
    /// LilyForge's synthesizer rendering to an audio device. The default.
    Synthesizer,
    /// A platform MIDI output port: a hardware or software synthesizer outside LilyForge.
    MidiPort,
}

/// One output a machine offers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct OutputDevice {
    /// The platform's identifier: stable across runs where the platform allows, and what a
    /// preference stores.
    pub id: String,
    /// The name to show.
    pub name: String,
    /// Which backend reaches it.
    pub backend: BackendKind,
    /// Whether it is the platform's default output of its kind.
    pub is_default: bool,
}

/// What a machine offers, per backend. An enumeration that failed says why, rather than looking
/// like an empty list.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct OutputInventory {
    /// Audio devices, or why they could not be listed.
    pub audio: Availability,
    /// MIDI output ports, or why they could not be listed.
    pub ports: Availability,
}

/// The outcome of enumerating one backend.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "status",
        rename_all = "kebab-case",
        rename_all_fields = "kebab-case"
    )
)]
pub enum Availability {
    /// The backend answered; `devices` may be empty.
    Listed {
        /// The outputs found.
        devices: Vec<OutputDevice>,
    },
    /// The backend is compiled out of this build.
    NotBuilt,
    /// The platform refused or failed.
    Failed {
        /// The platform's explanation.
        reason: String,
    },
}

impl Availability {
    /// The devices listed, or none.
    #[must_use]
    pub fn devices(&self) -> &[OutputDevice] {
        match self {
            Self::Listed { devices } => devices,
            Self::NotBuilt | Self::Failed { .. } => &[],
        }
    }
}

/// The voice a synthesizer session renders with.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "kind",
        rename_all = "kebab-case",
        rename_all_fields = "kebab-case"
    )
)]
pub enum ActiveVoice {
    /// LilyForge's asset-free proofreading voice.
    Proofreading {
        /// Why a requested SoundFont is not playing, when one was requested.
        fallback_reason: Option<String>,
    },
    /// A SoundFont the user supplied.
    SoundFont {
        /// The bank's name.
        name: String,
    },
    /// A MIDI port renders the sound; LilyForge synthesizes nothing.
    External,
}

/// The output a session is playing through.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct ActiveOutput {
    /// The backend.
    pub backend: BackendKind,
    /// The device's identifier.
    pub device_id: String,
    /// The device's name.
    pub device_name: String,
    /// The voice.
    pub voice: ActiveVoice,
    /// For a synthesizer, the device's sample rate.
    pub sample_rate: Option<u32>,
}

/// Why a session stopped working. Once set, the session cannot recover; open a new one.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(
    feature = "serde",
    serde(
        tag = "kind",
        rename_all = "kebab-case",
        rename_all_fields = "kebab-case"
    )
)]
pub enum PlaybackFault {
    /// The device disappeared or its stream was invalidated: unplugged, taken exclusively by another
    /// application, or reconfigured by the system (sleep and wake among them).
    DeviceLost,
}

/// Everything a transport displays, read without blocking the real-time side.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub struct PlaybackSnapshot {
    /// Where the transport is.
    pub state: TransportState,
    /// Where the playhead is.
    pub position: TimelinePosition,
    /// The timeline's duration at its own tempo.
    pub duration_micros: u64,
    /// The requested speed.
    pub speed_percent: u32,
    /// The requested output volume, in decibels. A MIDI port ignores it.
    pub volume_db: i32,
    /// Muted tracks, by index.
    pub muted: Vec<u16>,
    /// Soloed tracks, by index.
    pub soloed: Vec<u16>,
    /// The output.
    pub output: ActiveOutput,
    /// Why the session stopped working, if it has.
    pub fault: Option<PlaybackFault>,
    /// Audio underruns or late MIDI wake-ups observed so far.
    pub late_blocks: u64,
}
