// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask gen-ts` — run `packages/lilybridge-client`'s Node generator against
//! `crates/lilybridge/schemas/*.json`.
//!
//! This is the one command in `xtask` that requires Node — `docs/CI.md` and
//! `lilybridge`'s analysis both record that as a deliberate, load-bearing
//! choice for the schema-drift CI job alone, never for `cargo build --workspace`. A missing `node`
//! on `PATH` is reported by name, with the fix, rather than an opaque "command not found".

use std::process::Command;

use anyhow::{bail, Context as _, Result};

use crate::context::Context;
use crate::report;

/// Arguments for `gen-ts`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct Args {
    /// Skip `npm install`. Faster on a second run once `node_modules` already matches
    /// `package-lock.json`; wrong the first time or after a dependency bump.
    #[arg(long)]
    pub(crate) skip_install: bool,
}

/// Generate the TypeScript client from the committed JSON Schema files.
///
/// # Errors
///
/// Fails if `node`/`npm` are not on `PATH`, if `npm install` fails, or if the generator script
/// itself exits non-zero.
pub(crate) fn run(context: &Context, args: &Args) -> Result<()> {
    let package_dir = context.path("packages/lilybridge-client");
    anyhow::ensure!(
        package_dir.is_dir(),
        "expected {package_dir} to exist; run `cargo xtask gen-schema` first if this is a fresh \
         checkout with no `crates/lilybridge/schemas/` yet"
    );

    which("node").context(
        "`node` was not found on PATH; the schema-to-TypeScript pipeline needs Node.js (see \
         docs/DEPENDENCIES.md's Node tooling section) — install it and re-run \
         `cargo xtask gen-ts`. `cargo build --workspace` itself never needs this.",
    )?;
    let npm = which("npm").context("`npm` was not found on PATH alongside `node`")?;

    if !args.skip_install {
        report::step("gen-ts", "npm install");
        run_npm(&npm, &package_dir, &["install"], context.is_verbose())?;
    }

    report::step(
        "gen-ts",
        "generating TypeScript from crates/lilybridge/schemas/*.json",
    );
    run_npm(
        &npm,
        &package_dir,
        &["run", "generate"],
        context.is_verbose(),
    )?;

    report::info("generated packages/lilybridge-client/src/generated/*.ts");
    Ok(())
}

fn which(program: &str) -> Result<std::path::PathBuf> {
    let path_var = std::env::var_os("PATH").context("PATH is not set")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(program);
        if candidate.is_file() {
            return Ok(candidate);
        }
        #[cfg(windows)]
        {
            let with_exe = dir.join(format!("{program}.exe"));
            let with_cmd = dir.join(format!("{program}.cmd"));
            if with_exe.is_file() {
                return Ok(with_exe);
            }
            if with_cmd.is_file() {
                return Ok(with_cmd);
            }
        }
    }
    bail!("`{program}` was not found on PATH")
}

fn run_npm(
    npm: &std::path::Path,
    cwd: &camino::Utf8Path,
    args: &[&str],
    verbose: bool,
) -> Result<()> {
    if verbose {
        report::command(&format!("{} {}", npm.display(), args.join(" ")));
    }
    let status = Command::new(npm)
        .args(args)
        .current_dir(cwd)
        .status()
        .with_context(|| format!("running `npm {}` in {cwd}", args.join(" ")))?;
    anyhow::ensure!(
        status.success(),
        "`npm {}` exited with {status}",
        args.join(" ")
    );
    Ok(())
}
