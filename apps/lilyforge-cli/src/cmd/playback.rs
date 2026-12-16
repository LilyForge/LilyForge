// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge playback devices|play` — the playback backends, headlessly.
//!
//! `devices` answers what a machine can play through, per backend, and why a backend cannot answer.
//! `play` plays a MIDI file through the same `lilyplay` session the IDE uses — the same transport,
//! the same synthesizer, the same device handling — which is what makes it the qualification tool
//! for each platform in the desktop qualification matrix: a machine where `lilyforge playback play`
//! works is a machine where the IDE's transport works.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand, ValueEnum};
use lilyplay::control::TransportState;
use lilyplay::native::{self, OpenError, OutputRequest, PlaybackSession};
use lilyplay::output::{ActiveVoice, Availability, BackendKind, PlaybackFault};
use lilyplay::smf::Limits;
use lilyplay::soundfont::LoadedSoundFont;
use lilyplay::timeline::MidiTimeline;

use crate::cmd::midi::seconds;
use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{PlaybackDevicesResponse, PlaybackRunResponse, PlaybackStopReason};
use crate::output::Style;

/// How often `play` looks at the transport.
const POLL: Duration = Duration::from_millis(20);

/// The `playback` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List the audio devices and MIDI output ports this machine offers.
    Devices,
    /// Play a MIDI file through a playback backend until it ends, a limit is reached, or Ctrl-C.
    Play(PlayArgs),
}

/// A backend, as the command line names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub(crate) enum BackendArg {
    /// LilyForge's synthesizer on an audio device.
    Synthesizer,
    /// A platform MIDI output port.
    MidiPort,
}

/// Arguments for `playback play`.
#[derive(Debug, Args)]
pub(crate) struct PlayArgs {
    /// The MIDI file.
    #[arg(value_name = "FILE")]
    pub(crate) file: Utf8PathBuf,
    /// Which backend plays it.
    #[arg(long, value_enum, default_value = "synthesizer")]
    pub(crate) backend: BackendArg,
    /// The device or port id, as `playback devices` prints it. Defaults to the platform default.
    #[arg(long, value_name = "ID")]
    pub(crate) device: Option<String>,
    /// A SoundFont 2 file to synthesize with instead of the proofreading voice.
    #[arg(long, value_name = "PATH")]
    pub(crate) soundfont: Option<PathBuf>,
    /// Start this many seconds in.
    #[arg(long, value_name = "SECONDS", default_value_t = 0.0)]
    pub(crate) from: f64,
    /// Stop this many seconds in.
    #[arg(long, value_name = "SECONDS")]
    pub(crate) until: Option<f64>,
    /// Proofreading speed, 25–200 percent.
    #[arg(long, value_name = "PERCENT", default_value_t = 100)]
    pub(crate) speed: u32,
    /// Synthesizer output volume in decibels, −30 to +12. Ignored by a MIDI port.
    #[arg(
        long,
        value_name = "DB",
        default_value_t = 0,
        allow_hyphen_values = true
    )]
    pub(crate) volume: i32,
    /// Silence a track, by index as `midi inspect` prints it. Repeatable.
    #[arg(long, value_name = "TRACK")]
    pub(crate) mute: Vec<u16>,
    /// Play only these tracks. Repeatable.
    #[arg(long, value_name = "TRACK")]
    pub(crate) solo: Vec<u16>,
}

/// Run a `playback` subcommand.
///
/// # Errors
///
/// If the file exists but cannot be read.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Devices => devices(context),
        Command::Play(args) => play(context, args),
    }
}

fn devices(context: &Context) -> Result<Exit> {
    let inventory = native::inventory();
    let output = &context.output;
    output.json(&PlaybackDevicesResponse {
        inventory: inventory.clone(),
    })?;
    for (heading, availability) in [
        ("Audio devices (synthesizer)", &inventory.audio),
        ("MIDI output ports", &inventory.ports),
    ] {
        output.heading(heading);
        match availability {
            Availability::Listed { devices } if devices.is_empty() => output.line("  none"),
            Availability::Listed { devices } => {
                for device in devices {
                    let marker = if device.is_default { "*" } else { " " };
                    output.line(format!(
                        "{marker} {}  {}",
                        output.styled(Style::Bold, &device.name),
                        output.styled(Style::Dim, &device.id)
                    ));
                }
            }
            Availability::NotBuilt => output.line("  not built into this binary"),
            Availability::Failed { reason } => {
                output.line(format!("  {}", output.styled(Style::Yellow, reason)));
            }
        }
    }
    Ok(Exit::Success)
}

fn micros(seconds: f64) -> u64 {
    if seconds.is_finite() && seconds > 0.0 {
        // Saturating float-to-integer conversion: `as` clamps, which is the intended behaviour
        // for an absurd `--until`.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let value = (seconds * 1_000_000.0) as u64;
        value
    } else {
        0
    }
}

/// Open the requested output, reporting why not on standard error.
fn open(
    context: &Context,
    args: &PlayArgs,
    timeline: std::sync::Arc<MidiTimeline>,
) -> Option<PlaybackSession> {
    let output = &context.output;
    let (soundfont, soundfont_problem) = match &args.soundfont {
        None => (None, None),
        Some(path) => match LoadedSoundFont::load(path) {
            Ok(font) => (Some(font), None),
            Err(problem) => (None, Some(problem.to_string())),
        },
    };
    let request = OutputRequest {
        backend: match args.backend {
            BackendArg::Synthesizer => BackendKind::Synthesizer,
            BackendArg::MidiPort => BackendKind::MidiPort,
        },
        device_id: args.device.clone(),
        soundfont,
        soundfont_problem,
    };
    let session = match PlaybackSession::open(timeline, request) {
        Ok(session) => session,
        Err(problem) => {
            output.note(format!("{} {problem}", output.styled(Style::Red, "error:")));
            if matches!(
                problem,
                OpenError::NoDevice { .. } | OpenError::DeviceNotFound { .. }
            ) {
                output.advice(
                    Exit::NoPlaybackOutput,
                    "`lilyforge playback devices` lists what this machine can play through.",
                );
            }
            return None;
        }
    };
    if let ActiveVoice::Proofreading {
        fallback_reason: Some(reason),
    } = &session.output().voice
    {
        output.note(format!(
            "{} {reason}; playing with the proofreading voice",
            output.styled(Style::Yellow, "warning:")
        ));
    }
    Some(session)
}

fn play(context: &Context, args: &PlayArgs) -> Result<Exit> {
    let output = &context.output;
    let error =
        |message: String| output.note(format!("{} {message}", output.styled(Style::Red, "error:")));

    let bytes = match std::fs::read(&args.file) {
        Ok(bytes) => bytes,
        Err(problem) if problem.kind() == std::io::ErrorKind::NotFound => {
            error(format!("{} does not exist", args.file));
            return Ok(Exit::NotFound);
        }
        Err(problem) => {
            return Err(problem).with_context(|| format!("could not read {}", args.file))
        }
    };
    let timeline = match MidiTimeline::from_bytes(&bytes, Limits::DEFAULT) {
        Ok(timeline) => timeline,
        Err(problem) => {
            error(format!("{}: {problem}", args.file));
            return Ok(Exit::UserInput);
        }
    };

    let Some(mut session) = open(context, args, timeline) else {
        return Ok(Exit::NoPlaybackOutput);
    };
    for track in &args.mute {
        session.set_muted(*track, true);
    }
    for track in &args.solo {
        session.set_soloed(*track, true);
    }
    session.set_speed(args.speed);
    session.set_volume_db(args.volume);
    let from = micros(args.from);
    let until = args.until.map(micros);
    if from > 0 {
        session.seek(from);
    }
    session.play();
    output.note(format!(
        "playing {} through {} ({})",
        args.file,
        session.output().device_name,
        seconds(session.timeline().duration_micros())
    ));

    let mut last_second = u64::MAX;
    let reason = loop {
        std::thread::sleep(POLL);
        let snapshot = session.snapshot();
        if context.token.is_cancelled() {
            break PlaybackStopReason::Cancelled;
        }
        if snapshot.fault == Some(PlaybackFault::DeviceLost) {
            break PlaybackStopReason::DeviceLost;
        }
        if snapshot.state == TransportState::Ended {
            break PlaybackStopReason::Ended;
        }
        if until.is_some_and(|until| snapshot.position.micros >= until) {
            break PlaybackStopReason::Until;
        }
        let second = snapshot.position.micros / 1_000_000;
        if !output.is_json() && second != last_second && snapshot.state == TransportState::Playing {
            last_second = second;
            let bar = snapshot.position.bar_beat;
            output.note(format!(
                "  {}  bar {} beat {}",
                seconds(snapshot.position.micros),
                bar.bar,
                bar.beat
            ));
        }
    };

    session.pause();
    let snapshot = session.snapshot();
    let active = session.output().clone();
    let closed = session.close();
    output.json(&PlaybackRunResponse {
        path: args.file.to_string(),
        output: active,
        from_micros: from,
        stopped_at_micros: snapshot.position.micros,
        reason,
        late_blocks: snapshot.late_blocks,
        closed_cleanly: closed,
    })?;
    match reason {
        PlaybackStopReason::DeviceLost => {
            error("the output device was lost during playback".to_owned());
            Ok(Exit::NoPlaybackOutput)
        }
        PlaybackStopReason::Cancelled => Ok(Exit::Cancelled),
        PlaybackStopReason::Ended | PlaybackStopReason::Until => {
            output.line(format!(
                "stopped at {} ({} late audio blocks)",
                seconds(snapshot.position.micros),
                snapshot.late_blocks
            ));
            Ok(Exit::Success)
        }
    }
}
