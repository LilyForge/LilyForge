// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge convert` — LilyPond version upgrades via `convert-ly`, headlessly.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::Args;
use lilybuild::version::{apply_conversion, suggest_conversion};
use lilybuild::BuildError;
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::model::{OpenOptions, Project};

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::ConvertResponse;

/// Arguments for `convert`.
#[derive(Debug, Args)]
pub(crate) struct ConvertArgs {
    /// The project root, or a single score. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    path: Option<Utf8PathBuf>,
    /// Which entry point to check. Defaults to the project's default entry point.
    #[arg(long, value_name = "ENTRY")]
    entry: Option<Utf8PathBuf>,
    /// Write the conversion in place via `convert-ly -e`, keeping a `.ly~` backup. Without this,
    /// nothing is written: the diff is printed and the command exits `0`.
    #[arg(long)]
    apply: bool,
}

/// Run `convert`.
///
/// # Errors
///
/// Whatever opening the project or discovering a toolchain reports.
pub(crate) fn run(context: &mut Context, args: &ConvertArgs) -> Result<Exit> {
    let root = resolve_path(args.path.as_deref())?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let (project, _diagnostics) =
        Project::open(&root, &mut vfs, &OpenOptions::default(), &context.token)
            .context("cannot open the project")?;

    let Some(entry_point) = resolve_entry(&project, args.entry.as_deref()) else {
        anyhow::bail!("this project has no entry point to convert; pass --entry");
    };
    let Some(file) = project.index().by_id(entry_point) else {
        anyhow::bail!("the resolved entry point is not part of this project");
    };
    let file_path = file.path.clone();

    let registry = context
        .registry()
        .context("cannot discover LilyPond installations")?;
    let Some(toolchain) = registry.default().cloned() else {
        context.output.note("no LilyPond installation was found");
        context
            .output
            .advice(Exit::NoToolchain, "install LilyPond, or pass --lilypond");
        return Ok(Exit::NoToolchain);
    };
    let Some(convert_ly) = toolchain.companions().convert_ly.clone() else {
        anyhow::bail!(
            "no `convert-ly` was found beside {} — it ships with every LilyPond distribution's \
             `bin` directory",
            toolchain.binary()
        );
    };
    let to = toolchain.version();

    if args.apply {
        return apply(context, &file_path, &convert_ly, to);
    }
    propose(context, &file_path, &convert_ly, to)
}

fn apply(
    context: &mut Context,
    file: &VfsPath,
    convert_ly: &VfsPath,
    to: lilytool::LilyPondVersion,
) -> Result<Exit> {
    match apply_conversion(file, convert_ly) {
        Ok(outcome) => {
            let response = ConvertResponse {
                file: file.to_string(),
                changed: outcome.changed,
                from: None,
                to: Some(to),
                diff: None,
                backup: Some(outcome.backup.to_string()),
            };
            context.output.json(&response)?;
            context.output.heading(if outcome.changed {
                "converted"
            } else {
                "already up to date"
            });
            context.output.field(12, "backup", outcome.backup.as_str());
            Ok(Exit::Success)
        }
        Err(BuildError::ConvertLyFailed { exit_code, .. }) => {
            context.output.note(format!(
                "convert-ly could not process {file} (exit {})",
                exit_code.map_or_else(|| "signal".to_owned(), |code| code.to_string())
            ));
            Ok(Exit::UserInput)
        }
        Err(error) => Err(error.into()),
    }
}

fn propose(
    context: &mut Context,
    file: &VfsPath,
    convert_ly: &VfsPath,
    to: lilytool::LilyPondVersion,
) -> Result<Exit> {
    match suggest_conversion(file, convert_ly, to) {
        Ok(Some(proposal)) => {
            let response = ConvertResponse {
                file: file.to_string(),
                changed: true,
                from: Some(proposal.from),
                to: Some(proposal.to),
                diff: Some(proposal.diff.clone()),
                backup: None,
            };
            context.output.json(&response)?;
            context
                .output
                .heading(format!("{} -> {}", proposal.from, proposal.to));
            context.output.line(proposal.diff);
            Ok(Exit::Success)
        }
        Ok(None) => {
            let response = ConvertResponse {
                file: file.to_string(),
                changed: false,
                from: None,
                to: Some(to),
                diff: None,
                backup: None,
            };
            context.output.json(&response)?;
            context.output.heading("already up to date");
            Ok(Exit::Success)
        }
        Err(BuildError::ConvertLyFailed { exit_code, .. }) => {
            context.output.note(format!(
                "convert-ly could not process {file} (exit {})",
                exit_code.map_or_else(|| "signal".to_owned(), |code| code.to_string())
            ));
            Ok(Exit::UserInput)
        }
        Err(error) => Err(error.into()),
    }
}

/// Resolve the path argument to an absolute [`VfsPath`], as `build.rs` does.
fn resolve_path(path: Option<&camino::Utf8Path>) -> Result<VfsPath> {
    let cwd = std::env::current_dir().context("cannot read the current directory")?;
    let cwd = Utf8PathBuf::from_path_buf(cwd)
        .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;

    match path {
        Some(path) if path.is_absolute() => Ok(VfsPath::new(path)?),
        Some(path) => Ok(VfsPath::new(&cwd)?.join(path)?),
        None => Ok(VfsPath::new(&cwd)?),
    }
}

/// The entry point named by `--entry`, or the project's default.
fn resolve_entry(
    project: &Project,
    entry: Option<&camino::Utf8Path>,
) -> Option<lilyproject::model::ProjectFileId> {
    match entry {
        Some(relative) => project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with(relative.as_str()))
            .map(|file| file.id),
        None => project.default_entry_point().map(|entry| entry.file),
    }
}
