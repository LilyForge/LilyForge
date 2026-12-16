// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge artifact` — build outputs, headlessly.
//!
//! # What a one-shot process can honestly say
//!
//! The IDE's Artifact Manager lists artifacts from **this session's build history**, so every row
//! carries the target, profile and LilyPond that produced it. A CLI invocation has no session: it
//! starts, answers, and exits. So this command reports the files in the project's output
//! directory, and says so — a file's size, format and modification time are facts about the file,
//! and attributing it to a target it merely resembles would be a guess dressed as provenance.
//!
//! That difference is deliberate and documented rather than papered over. `lilyforge build --json`
//! is where a script gets real provenance: its outcome names exactly the artifacts that build
//! produced.
//!
//! # `clean` deletes, so it asks
//!
//! Nothing is removed without `--yes`. Without it, the command prints exactly what it would remove
//! and exits successfully, which is also what a script should run first.

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use lilycore::vfs::VfsPath;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{ArtifactCleanResponse, ArtifactFileSummary, ArtifactListResponse};
use crate::output::Style;

/// The `artifact` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List the files in a project's output directory.
    List(ListArgs),
    /// Copy one output file somewhere else, without touching the build cache.
    Export(ExportArgs),
    /// Remove derived output. Prints what it would remove unless `--yes` is given.
    Clean(CleanArgs),
}

/// Arguments for `artifact list`.
#[derive(Debug, Args)]
pub(crate) struct ListArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<Utf8PathBuf>,
    /// Only files with this extension, e.g. `svg`.
    #[arg(long, value_name = "FORMAT")]
    pub(crate) format: Option<String>,
}

/// Arguments for `artifact export`.
#[derive(Debug, Args)]
pub(crate) struct ExportArgs {
    /// The output file to copy, relative to the project's output directory or absolute.
    #[arg(value_name = "FILE")]
    pub(crate) file: Utf8PathBuf,
    /// Where to write the copy.
    #[arg(value_name = "DESTINATION")]
    pub(crate) destination: Utf8PathBuf,
    /// The project root. Defaults to the current directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) path: Option<Utf8PathBuf>,
}

/// Arguments for `artifact clean`.
#[derive(Debug, Args)]
pub(crate) struct CleanArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<Utf8PathBuf>,
    /// Only files with this extension.
    #[arg(long, value_name = "FORMAT")]
    pub(crate) format: Option<String>,
    /// Actually delete. Without it, this prints what would be removed and changes nothing.
    #[arg(long)]
    pub(crate) yes: bool,
}

/// Run an `artifact` subcommand.
///
/// # Errors
///
/// If the project cannot be opened, or a file cannot be read or written.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::List(args) => list(context, args),
        Command::Export(args) => export(context, args),
        Command::Clean(args) => clean(context, args),
    }
}

fn list(context: &mut Context, args: &ListArgs) -> Result<Exit> {
    let root = super::target::resolve_root(args.path.as_deref())?;
    let project = super::target::open(&root, &context.token)?;
    let output_dir = project.output_dir();

    let files = scan(&output_dir, args.format.as_deref());
    let response = ArtifactListResponse {
        output_dir: output_dir.as_str().to_owned(),
        total: files.len(),
        files,
    };

    let output = &context.output;
    output.json(&response)?;

    if response.files.is_empty() {
        output.line(format!(
            "No output in {}. Run `lilyforge build` to produce some.",
            response.output_dir
        ));
        return Ok(Exit::Success);
    }

    output.heading(format!("Output in {}", response.output_dir));
    for file in &response.files {
        output.line(format!(
            "  {:40}  {:>10}  {}",
            file.name,
            human_size(file.size),
            output.styled(Style::Dim, &file.format)
        ));
    }
    Ok(Exit::Success)
}

fn export(context: &mut Context, args: &ExportArgs) -> Result<Exit> {
    let root = super::target::resolve_root(args.path.as_deref())?;
    let project = super::target::open(&root, &context.token)?;
    let output_dir = project.output_dir();

    let source = if args.file.is_absolute() {
        VfsPath::new(&args.file).context("that source path is not usable")?
    } else {
        output_dir
            .join(&args.file)
            .context("that source path is not inside the output directory")?
    };
    let destination = if args.destination.is_absolute() {
        VfsPath::new(&args.destination).context("that destination path is not usable")?
    } else {
        super::target::resolve_root(None)?
            .join(&args.destination)
            .context("that destination path is not usable")?
    };

    if !source.as_std_path().exists() {
        context
            .output
            .note(format!("{source} is not there; rebuild to produce it."));
        return Ok(Exit::NotFound);
    }
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent.as_std_path())
            .with_context(|| format!("cannot create {parent}"))?;
    }
    let bytes = std::fs::copy(source.as_std_path(), destination.as_std_path())
        .with_context(|| format!("cannot copy {source} to {destination}"))?;

    let output = &context.output;
    output.json(&serde_json::json!({
        "source": source.as_str(),
        "destination": destination.as_str(),
        "bytes": bytes,
    }))?;
    output.line(format!("Copied {} to {destination}.", human_size(bytes)));
    Ok(Exit::Success)
}

fn clean(context: &mut Context, args: &CleanArgs) -> Result<Exit> {
    let root = super::target::resolve_root(args.path.as_deref())?;
    let project = super::target::open(&root, &context.token)?;
    let output_dir = project.output_dir();

    let files = scan(&output_dir, args.format.as_deref());
    let mut removed = Vec::new();
    let mut bytes = 0;
    for file in &files {
        let Ok(path) = output_dir.join(&file.name) else {
            continue;
        };
        // Bounded to the project's declared output directory, and only ever a plain file: a
        // `clean` that could reach a directory or a path outside `build.output-dir` is not a
        // clean, it is a `rm -rf` with a friendly name.
        if !path.starts_with(&output_dir) || !path.as_std_path().is_file() {
            continue;
        }
        if args.yes {
            if let Err(error) = std::fs::remove_file(path.as_std_path()) {
                context
                    .output
                    .note(format!("cannot remove {path}: {error}"));
                continue;
            }
        }
        bytes += file.size;
        removed.push(file.name.clone());
    }

    let response = ArtifactCleanResponse {
        applied: args.yes,
        output_dir: output_dir.as_str().to_owned(),
        removed,
        bytes,
    };

    let output = &context.output;
    output.json(&response)?;
    if response.removed.is_empty() {
        output.line(format!("Nothing to remove in {}.", response.output_dir));
    } else if response.applied {
        output.line(format!(
            "Removed {} file(s), {} from {}.",
            response.removed.len(),
            human_size(response.bytes),
            response.output_dir
        ));
    } else {
        output.line(format!(
            "Would remove {} file(s), {} from {}. Re-run with --yes.",
            response.removed.len(),
            human_size(response.bytes),
            response.output_dir
        ));
        for name in &response.removed {
            output.line(format!("  {name}"));
        }
    }
    Ok(Exit::Success)
}

/// Every plain file directly inside `dir`, optionally filtered by extension.
///
/// One level deep, not a recursive walk: `build.output-dir` is where LilyPond writes, and
/// descending into whatever a user happens to keep under it is not this command's business.
fn scan(dir: &VfsPath, format: Option<&str>) -> Vec<ArtifactFileSummary> {
    let Ok(entries) = std::fs::read_dir(dir.as_std_path()) else {
        return Vec::new();
    };
    let mut files: Vec<ArtifactFileSummary> = entries
        .flatten()
        .filter_map(|entry| {
            let metadata = entry.metadata().ok()?;
            if !metadata.is_file() {
                return None;
            }
            let name = entry.file_name().to_str()?.to_owned();
            let extension = std::path::Path::new(&name)
                .extension()
                .and_then(std::ffi::OsStr::to_str)
                .unwrap_or_default()
                .to_owned();
            if format.is_some_and(|wanted| wanted != extension) {
                return None;
            }
            Some(ArtifactFileSummary {
                name,
                format: extension,
                size: metadata.len(),
                modified_unix_ms: metadata
                    .modified()
                    .ok()
                    .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                    .and_then(|since| u64::try_from(since.as_millis()).ok()),
            })
        })
        .collect();
    files.sort_by(|left, right| left.name.cmp(&right.name));
    files
}

/// A byte count a person reads, not a number they count digits in.
fn human_size(bytes: u64) -> String {
    #[allow(
        clippy::cast_precision_loss,
        reason = "a display rounding of a file size; a score's SVG is kilobytes, and an f64 is \
                  exact to 2^53 bytes regardless."
    )]
    let value = bytes as f64;
    for (limit, unit) in [(1024.0 * 1024.0, "MB"), (1024.0, "kB")] {
        if value >= limit {
            return format!("{:.1} {unit}", value / limit);
        }
    }
    format!("{bytes} B")
}
