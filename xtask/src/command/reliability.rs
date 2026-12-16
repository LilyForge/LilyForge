// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask reliability` — stable cancellation, soak and injected-failure contracts.
//!
//! This command is intentionally an orchestrator over the production crates and frontend tests.
//! It does not reproduce their schedulers, transports, watchers or preview algorithms in a
//! benchmark-only implementation.

use anyhow::Result;
use clap::{Args as ClapArgs, Subcommand};

use crate::context::Context;
use crate::sh::Cmd;

/// Arguments to `cargo xtask reliability`.
#[derive(Debug, Clone, ClapArgs)]
pub(crate) struct Args {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Subcommand)]
enum Command {
    /// Run bounded ownership and stale-result stress contracts.
    Soak,
    /// Run deterministic malformed-input, process, cache, watcher and bridge fault contracts.
    Fault,
}

/// Run the requested reliability suite.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    match args.command {
        Command::Soak => soak(context),
        Command::Fault => fault(context),
    }
}

fn soak(context: &Context) -> Result<()> {
    Cmd::new(context, "npm")
        .args([
            "--prefix",
            "apps/lilyforge",
            "test",
            "--",
            "--run",
            "src/bridge/client.reliability.test.ts",
            "src/project/projectLifecycle.test.ts",
            "src/search/searchStore.test.ts",
            "src/preview/pages/virtualization.test.ts",
            "src/preview/artifacts/fetchArtifact.test.ts",
            "src/editor/sync/fileSync.test.ts",
            "src/editor/tabs/tabsStore.test.ts",
            "src/stores/buildStore.test.ts",
        ])
        .next_step("fix retained request/listener/model state or stale generation publication")
        .run()?;
    Cmd::new(context, "cargo")
        .args([
            "test",
            "--package",
            "lilybridge",
            "--package",
            "lilybuild",
            "--package",
            "lilyproject",
            "--all-features",
        ])
        .env("CARGO_BUILD_JOBS", "1")
        .next_step("fix the task, watcher, queue, cache, or bounded-stream ownership failure")
        .run()?;
    Ok(())
}

fn fault(context: &Context) -> Result<()> {
    Cmd::new(context, "npm")
        .args([
            "--prefix",
            "apps/lilyforge",
            "test",
            "--",
            "--run",
            "src/bridge/client.reliability.test.ts",
            "src/editor/transport/LilyBridgeMessageTransport.test.ts",
            "src/preview/artifacts/fetchArtifact.test.ts",
            "src/debugger/scheme-console/schemeConsoleStore.test.ts",
        ])
        .next_step("fix the frontend transport/artifact failure contract above")
        .run()?;
    Cmd::new(context, "cargo")
        .args([
            "test",
            "--package",
            "lilybridge",
            "--package",
            "lilybuild",
            "--package",
            "lilyproject",
            "--package",
            "grobtrace",
            "--all-features",
        ])
        .env("CARGO_BUILD_JOBS", "1")
        .next_step(
            "fix the malformed artifact, cache, process, watcher, or shutdown contract above",
        )
        .run()?;
    Ok(())
}
