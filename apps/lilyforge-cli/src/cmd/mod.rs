// SPDX-License-Identifier: GPL-3.0-or-later

//! The command groups.
//!
//! # The architecture that has to survive twenty-four extensions
//!
//! One module per group, each owning its own `Subcommand` enum and its own `run`. Adding a group is
//! **one module and one variant of [`Commands`]** — no registration table, no dispatch map, no
//! trait to implement, nothing to remember. The compiler's exhaustiveness check on the `match` in
//! [`dispatch`] is what makes forgetting the second half impossible.
//!
//! This matters because every capability adds a group, and any structure with more than two places
//! to touch will be got wrong by at least one of them.
//!
//! # The standing rule
//!
//! **Every change that adds a capability adds the CLI subcommand that exposes it**, here, plus its
//! entry in `docs/CLI.md` and any new exit code in `crate::exit`. `docs/ARCHITECTURE.md` §3.13
//! makes this the enforcement mechanism for ADR-0004: a feature that cannot be driven from the CLI
//! has logic in the GUI, and that is a defect.

pub(crate) mod artifact;
pub(crate) mod build;
pub(crate) mod catalog;
pub(crate) mod check;
pub(crate) mod config;
pub(crate) mod convert;
pub(crate) mod docs;
pub(crate) mod fmt;
pub(crate) mod grob;
pub(crate) mod midi;
pub(crate) mod playback;
pub(crate) mod project;
pub(crate) mod search;
pub(crate) mod snippet;
pub(crate) mod target;
pub(crate) mod toolchain;
pub(crate) mod transform;

#[cfg(feature = "fixtures")]
pub(crate) mod fixtures;

use anyhow::Result;
use clap::Subcommand;

use crate::ctx::Context;
use crate::exit::Exit;

/// The command groups.
#[derive(Debug, Subcommand)]
pub(crate) enum Commands {
    /// Find and inspect LilyPond installations.
    #[command(subcommand)]
    Toolchain(toolchain::Command),

    /// Inspect the resolved configuration.
    #[command(subcommand)]
    Config(config::Command),

    /// Work with a LilyPond project: its manifest, file index and include graph.
    #[command(subcommand)]
    Project(project::Command),

    /// Compile a LilyPond project or a single score.
    Build(build::BuildArgs),

    /// Upgrade a score to a newer LilyPond version via `convert-ly`.
    Convert(convert::ConvertArgs),

    /// Format a LilyPond file canonically.
    Fmt(fmt::FmtArgs),

    /// Run `lilyparse`'s static diagnostics over a project, without invoking LilyPond.
    Check(check::CheckArgs),

    /// Inspect grobs from an already-produced `groblens` manifest.
    #[command(subcommand)]
    Grob(grob::Command),

    /// Search (and optionally replace) across a project's own indexed files.
    Search(search::SearchArgs),

    /// List what this project can build.
    #[command(subcommand)]
    Target(target::Command),

    /// Browse the version-matched grob, interface, context and property database.
    #[command(subcommand)]
    Catalog(catalog::Command),

    /// Search the installed LilyPond manuals.
    #[command(subcommand)]
    Docs(docs::Command),

    /// Manage and render versioned LilyPond snippets.
    #[command(subcommand)]
    Snippet(snippet::Command),

    /// List, export and clean a project's build output.
    #[command(subcommand)]
    Artifact(artifact::Command),

    /// Plan, verify and apply semantic source transformations.
    #[command(subcommand)]
    Transform(transform::Command),

    /// Inspect a MIDI artifact the way playback reads it.
    #[command(subcommand)]
    Midi(midi::Command),

    /// List playback outputs and play a MIDI file through one.
    #[command(subcommand)]
    Playback(playback::Command),

    /// Work with the shared test corpus.
    ///
    /// Present only in a build with the `fixtures` feature, which is not the default. See
    /// `crate::cmd::fixtures` for why.
    #[cfg(feature = "fixtures")]
    #[command(subcommand)]
    Fixtures(fixtures::Command),
}

/// Run a command.
///
/// # Errors
///
/// Whatever the command reports. An error here is [`Exit::Failure`] unless the command chose
/// another code; a command that wants a different one returns it rather than failing.
pub(crate) fn dispatch(context: &mut Context, command: &Commands) -> Result<Exit> {
    match command {
        Commands::Toolchain(command) => toolchain::run(context, command),
        Commands::Config(command) => config::run(context, command),
        Commands::Project(command) => project::run(context, command),
        Commands::Build(args) => build::run(context, args),
        Commands::Convert(args) => convert::run(context, args),
        Commands::Fmt(args) => fmt::run(context, args),
        Commands::Check(args) => check::run(context, args),
        Commands::Grob(command) => grob::run(context, command),
        Commands::Search(args) => search::run(context, args),
        Commands::Target(command) => target::run(context, command),
        Commands::Catalog(command) => catalog::run(context, command),
        Commands::Docs(command) => docs::run(context, command),
        Commands::Snippet(command) => snippet::run(context, command),
        Commands::Artifact(command) => artifact::run(context, command),
        Commands::Transform(command) => transform::run(context, command),
        Commands::Midi(command) => midi::run(context, command),
        Commands::Playback(command) => playback::run(context, command),
        #[cfg(feature = "fixtures")]
        Commands::Fixtures(command) => fixtures::run(context, command),
    }
}
