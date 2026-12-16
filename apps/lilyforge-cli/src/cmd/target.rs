// SPDX-License-Identifier: GPL-3.0-or-later

//! `lilyforge target` — what this project can build, headlessly.
//!
//! # Why this is not `project entries`
//!
//! An entry point is a file that can be compiled. A **target** is a thing a user asks for: that
//! entry point, under a profile, producing an output of a declared role. Listing entry points
//! answers half the question; `lilyforge target list` answers it whole, and prints the same target
//! ids the IDE persists and `lilyforge build --target` accepts — which is what makes the two
//! surfaces name the same objects rather than merely describe similar ones (ADR-0004).

use anyhow::{Context as _, Result};
use camino::Utf8PathBuf;
use clap::{Args, Subcommand};
use lilycore::vfs::{CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use lilyproject::model::{OpenOptions, Project};
use lilyproject::target;

use crate::ctx::Context;
use crate::exit::Exit;
use crate::json::{TargetListResponse, TargetSummary};
use crate::output::Style;

/// The `target` group.
#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List every build target this project offers, with its profile and availability.
    List(ListArgs),
}

/// Arguments for `target list`.
#[derive(Debug, Args)]
pub(crate) struct ListArgs {
    /// The project root. Defaults to the current directory.
    #[arg(value_name = "PATH")]
    pub(crate) path: Option<Utf8PathBuf>,
    /// List targets under this profile instead of the project's default.
    #[arg(long, value_name = "PROFILE")]
    pub(crate) profile: Option<String>,
}

/// Run a `target` subcommand.
///
/// # Errors
///
/// If the project cannot be opened. A project with no entry point at all is **not** an error: it
/// is an empty list, which is the true answer for a library of `.ily` files.
pub(crate) fn run(context: &mut Context, command: &Command) -> Result<Exit> {
    match command {
        Command::List(args) => list(context, args),
    }
}

fn list(context: &mut Context, args: &ListArgs) -> Result<Exit> {
    let root = resolve_root(args.path.as_deref())?;
    let project = open(&root, &context.token)?;

    let profiles = target::available_profiles(&project);
    let default_profile = target::default_profile(&project);
    let profile = args
        .profile
        .clone()
        .unwrap_or_else(|| default_profile.clone());

    let targets: Vec<TargetSummary> = if args.profile.is_some() {
        // An explicit profile asks for the same entry points under a different profile, which is
        // exactly `target_for` per entry point rather than `targets`'s default-profile view.
        project
            .entry_points()
            .iter()
            .filter_map(|entry| {
                let relative = relative_path(&project, entry.file)?;
                target::target_for(&project, &relative, &profile)
            })
            .map(|found| TargetSummary::of(&found))
            .collect()
    } else {
        target::targets(&project)
            .iter()
            .map(TargetSummary::of)
            .collect()
    };

    let response = TargetListResponse {
        root: root.as_str().to_owned(),
        profiles,
        default_profile,
        default_target: target::default_target(&project).map(|found| found.id.key()),
        targets,
    };

    let output = &context.output;
    output.json(&response)?;

    if response.targets.is_empty() {
        output.line("This project declares no entry point, so it has no build targets.");
        return Ok(Exit::Success);
    }

    output.heading("Targets");
    for summary in &response.targets {
        let marker = if summary.is_default { "*" } else { " " };
        output.line(format!(
            "{marker} {}  {}",
            output.styled(Style::Bold, &summary.name),
            output.styled(Style::Dim, &summary.id)
        ));
        output.field(14, "entry", &summary.entry);
        output.field(14, "profile", &summary.profile);
        output.field(14, "origin", &summary.origin);
        if let Some(role) = &summary.role {
            output.field(14, "role", role);
        }
        if !summary.unavailable.is_empty() {
            output.field(
                14,
                "unavailable",
                output.styled(Style::Yellow, &summary.unavailable.join("; ")),
            );
        }
    }

    output.blank();
    output.line(format!(
        "Profiles: {} (default: {})",
        response.profiles.join(", "),
        response.default_profile
    ));

    Ok(Exit::Success)
}

/// One entry point's path relative to the project root.
fn relative_path(project: &Project, file: lilyproject::model::ProjectFileId) -> Option<String> {
    let path = &project.index().by_id(file)?.path;
    Some(
        path.as_str()
            .strip_prefix(project.root().as_str())
            .map_or_else(
                || path.as_str().to_owned(),
                |rest| rest.trim_start_matches('/').to_owned(),
            ),
    )
}

/// The project root to open: the argument, or the current directory.
///
/// # Errors
///
/// If the current directory cannot be determined or is not valid UTF-8.
pub(crate) fn resolve_root(path: Option<&camino::Utf8Path>) -> Result<VfsPath> {
    if let Some(path) = path {
        return VfsPath::new(path).context("that project path is not usable");
    }
    let cwd = std::env::current_dir().context("cannot determine the current directory")?;
    let cwd = Utf8PathBuf::from_path_buf(cwd)
        .map_err(|path| anyhow::anyhow!("the current directory {} is not UTF-8", path.display()))?;
    VfsPath::new(cwd).context("the current directory is not usable as a project root")
}

/// Open a project with its include graph resolved, which is what target availability needs.
///
/// # Errors
///
/// Whatever [`Project::open`] reports.
pub(crate) fn open(root: &VfsPath, token: &lilycore::cancel::CancellationToken) -> Result<Project> {
    let mut vfs = Vfs::new(
        std::sync::Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let opts = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(root, &mut vfs, &opts, token)
        .with_context(|| format!("cannot open {root} as a project"))?;
    Ok(project)
}
