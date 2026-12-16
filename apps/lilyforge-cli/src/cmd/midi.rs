// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge midi inspect` — what a MIDI artifact contains, as playback reads it.
//!
//! The answer is `lilyplay`'s own reading — the same limits, the same tempo map, the same track
//! facts the IDE's transport uses — so a file that plays oddly can be examined headlessly with the
//! reader that plays it rather than with a different tool's idea of the format.

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use lilyplay::smf::{self, Limits, SmfError};
use lilyplay::timeline::MidiTimeline;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{MidiInspectResponse, MidiMeterChange, MidiTempoChange};
use crate::output::Style;

/// The `midi` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// Read a MIDI file under playback's limits and report its tracks, tempo and meter.
    Inspect(InspectArgs),
}

/// Arguments for `midi inspect`.
#[derive(Debug, Args)]
pub(crate) struct InspectArgs {
    /// The MIDI file.
    #[arg(value_name = "FILE")]
    pub(crate) file: Utf8PathBuf,
}

/// Run a `midi` subcommand.
///
/// # Errors
///
/// If the file exists but cannot be read.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::Inspect(args) => inspect(context, args),
    }
}

fn inspect(context: &Context, args: &InspectArgs) -> Result<Exit> {
    let output = &context.output;
    let bytes = match std::fs::read(&args.file) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            output.note(format!(
                "{} {} does not exist",
                output.styled(Style::Red, "error:"),
                args.file
            ));
            return Ok(Exit::NotFound);
        }
        Err(error) => return Err(error).with_context(|| format!("could not read {}", args.file)),
    };
    let file = match smf::read(&bytes, Limits::DEFAULT) {
        Ok(file) => file,
        Err(error) => {
            output.note(format!(
                "{} {}: {error}",
                output.styled(Style::Red, "error:"),
                args.file
            ));
            if matches!(error, SmfError::Unsupported(_) | SmfError::TooLarge { .. }) {
                output.note("Playback reads formats 0 and 1 with a ticks-per-quarter division, up to 16 MiB, 256 tracks and two million events.");
            }
            return Ok(Exit::UserInput);
        }
    };
    let timeline = MidiTimeline::from_file(&file);
    let ppq = timeline.ppq();
    let response = MidiInspectResponse {
        path: args.file.to_string(),
        format: timeline.format(),
        ppq,
        duration_micros: timeline.duration_micros(),
        end_tick: timeline.end_tick(),
        events: timeline.events().len(),
        skipped_events: timeline.skipped_events(),
        tracks: timeline.tracks().to_vec(),
        tempo: timeline
            .tempo()
            .changes()
            .map(|(tick, micros_per_quarter)| MidiTempoChange {
                tick,
                micros: timeline.tempo().micros_at(tick),
                micros_per_quarter,
                quarter_notes_per_minute: 60_000_000.0 / f64::from(micros_per_quarter),
            })
            .collect(),
        meter: timeline
            .meter()
            .changes()
            .map(|(tick, bar, numerator, denominator)| MidiMeterChange {
                tick,
                bar,
                numerator,
                denominator,
            })
            .collect(),
    };
    output.json(&response)?;
    print_human(&context.output, &response);
    Ok(Exit::Success)
}

fn print_human(output: &crate::output::Output, response: &MidiInspectResponse) {
    let ppq = response.ppq;
    output.heading(&response.path);
    output.field(
        12,
        "format",
        format!("{:?}, {ppq} ticks per quarter", response.format),
    );
    output.field(12, "duration", seconds(response.duration_micros));
    output.field(
        12,
        "events",
        format!(
            "{} kept, {} skipped",
            response.events, response.skipped_events
        ),
    );
    output.heading("Tempo");
    for change in &response.tempo {
        output.line(format!(
            "  {:>8}  tick {:>7}  ♩ = {:.2}",
            seconds(change.micros),
            change.tick,
            change.quarter_notes_per_minute
        ));
    }
    output.heading("Meter");
    for change in &response.meter {
        output.line(format!(
            "  bar {:>4}  tick {:>7}  {}/{}",
            change.bar, change.tick, change.numerator, change.denominator
        ));
    }
    output.heading("Tracks");
    for track in &response.tracks {
        let channels: Vec<String> = (0..16u8)
            .filter(|channel| track.channels & (1 << channel) != 0)
            .map(|channel| (channel + 1).to_string())
            .collect();
        output.line(format!(
            "  {:>3}  {}  {}",
            track.index,
            output.styled(Style::Bold, track.name.as_deref().unwrap_or("(unnamed)")),
            output.styled(Style::Dim, track.instrument.as_deref().unwrap_or(""))
        ));
        output.field(
            14,
            "notes",
            format!(
                "{} on channel(s) {}",
                track.notes,
                if channels.is_empty() {
                    "—".to_owned()
                } else {
                    channels.join(", ")
                }
            ),
        );
    }
}

/// `m:ss.mmm`.
pub(crate) fn seconds(micros: u64) -> String {
    let millis = micros / 1000;
    format!(
        "{}:{:02}.{:03}",
        millis / 60_000,
        millis / 1000 % 60,
        millis % 1000
    )
}
