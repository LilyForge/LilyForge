// SPDX-License-Identifier: MIT OR Apache-2.0

//! Workspace automation for LilyForge, invoked as `cargo xtask <command>`.
//!
//! `xtask` exists so that the operations a contributor and CI both need are written once, in
//! Rust, and behave identically on Linux, macOS and Windows. Nothing here shells out to `sh`, and
//! no path is built by string concatenation.
//!
//! Adding a subcommand means adding a module under [`command`] and a variant to [`Command`];
//! nothing else moves.

// `docs/CONVENTIONS.md` §1.1 requires both at every crate root.
#![deny(missing_docs)]
#![forbid(unsafe_code)]

mod command;
mod context;
#[cfg(test)]
mod issue_forms;
mod layers;
mod report;
mod sexpr;
mod sh;

use std::io::Write as _;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

use crate::context::Context;

/// The `cargo xtask` command line.
#[derive(Debug, Parser)]
#[command(
    name = "cargo xtask",
    about = "Workspace automation for LilyForge",
    version,
    disable_help_subcommand = true
)]
struct Cli {
    /// Echo every command line before it runs. Repeat for more detail.
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    verbose: u8,

    #[command(subcommand)]
    command: Command,
}

/// The subcommands. One module under [`command`] implements each.
#[derive(Debug, Subcommand)]
enum Command {
    /// Verify the dependency graph against the layer policy in `layers.toml`.
    CheckLayers(command::check_layers::Args),
    /// Verify every `apps/lilyforge` `ls/*` dispatcher handler is thin.
    CheckLsHandlers(command::check_ls_handlers::Args),
    /// Run the local equivalent of the CI pipeline, failing fast.
    Ci(command::ci::Args),
    /// Build the rustdoc and the mdBook.
    Docs(command::docs::Args),
    /// Format the workspace.
    Fmt(command::fmt::Args),
    /// Regenerate `lilybuild`'s golden log corpus against an installed LilyPond.
    CaptureLogs(command::capture_logs::Args),
    /// Extract `lilyparse`'s builtin database from a real LilyPond installation.
    GenBuiltins(command::gen_builtins::Args),
    /// Generate `groblens`'s Scheme probe from a real LilyPond installation.
    GenProbe(command::gen_probe::Args),
    /// Write `lilybridge`'s JSON Schema files from its Rust DTOs.
    GenSchema(command::gen_schema::Args),
    /// Generate `packages/lilybridge-client`'s TypeScript from `lilybridge`'s JSON Schema files.
    GenTs(command::gen_ts::Args),
    /// Measure `lilyparse`'s differential conformance against a real LilyPond and publish
    /// `docs/CONFORMANCE.md`.
    MeasureConformance(command::measure_conformance::Args),
    /// List or generate the deterministic performance workload corpus.
    Perf(command::perf::Args),
    /// Check, set or plan the product version a release is built from.
    Release(command::release::Args),
    /// Run deterministic soak and fault-injection contracts.
    Reliability(command::reliability::Args),
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    let context = match Context::discover(cli.verbose) {
        Ok(context) => context,
        Err(error) => return report_failure(&error),
    };

    let outcome = match cli.command {
        Command::CheckLayers(args) => command::check_layers::run(&context, args),
        Command::CheckLsHandlers(args) => command::check_ls_handlers::run(&context, args),
        Command::Ci(args) => command::ci::run(&context, args),
        Command::Docs(args) => command::docs::run(&context, args),
        Command::Fmt(args) => command::fmt::run(&context, args),
        Command::CaptureLogs(args) => command::capture_logs::run(&context, &args),
        Command::GenBuiltins(args) => command::gen_builtins::run(&context, &args),
        Command::GenProbe(args) => command::gen_probe::run(&context, &args),
        Command::GenSchema(args) => command::gen_schema::run(&context, &args),
        Command::GenTs(args) => command::gen_ts::run(&context, &args),
        Command::MeasureConformance(args) => command::measure_conformance::run(&context, &args),
        Command::Perf(args) => command::perf::run(&context, &args),
        Command::Release(args) => command::release::run(&context, args),
        Command::Reliability(args) => command::reliability::run(&context, &args),
    };

    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => report_failure(&error),
    }
}

/// Print the whole error chain and return a failing exit code.
///
/// `anyhow`'s own `Debug` rendering is used deliberately: every fallible step in `xtask` attaches
/// context, so the chain reads as a description of what was being attempted when it failed.
fn report_failure(error: &anyhow::Error) -> ExitCode {
    let mut stderr = std::io::stderr().lock();
    // If we cannot even write the error, there is nothing further to try; the exit code still
    // carries the failure.
    let _ = writeln!(stderr, "xtask: {error:?}");
    ExitCode::FAILURE
}
