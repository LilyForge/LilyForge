// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask fmt` — format the workspace.

use anyhow::Result;

use crate::context::Context;
use crate::report;
use crate::sh::Cmd;

/// Arguments for `fmt`.
///
/// `Copy` because it is a bag of flags: the subcommand signature takes it by value, and a
/// by-value argument that is never consumed is a lint.
#[derive(Debug, Clone, Copy, clap::Args)]
pub(crate) struct Args {
    /// Report what would change instead of changing it. This is what CI runs.
    #[arg(long)]
    pub(crate) check: bool,
}

/// Format, or check formatting.
///
/// # Errors
///
/// Fails if `rustfmt` is unavailable, or — with `--check` — if any file is not formatted.
pub(crate) fn run(context: &Context, args: Args) -> Result<()> {
    let mut cargo_fmt = Cmd::new(context, "cargo").args(["fmt", "--all"]);
    if args.check {
        cargo_fmt = cargo_fmt
            .args(["--check"])
            .next_step("run `cargo xtask fmt` to apply the formatting");
    }
    report::step("fmt", "cargo fmt --all");
    cargo_fmt.run()?;

    // `docs/CONVENTIONS.md` §5 requires Markdown to lint cleanly under `markdownlint` with the
    // line length relaxed to 100, but no Markdown formatter is configured in this repository and
    // this work does not add one — adding a Node dependency to the Rust formatting path would
    // contradict the requirement that the workspace build with only Rust installed. Say so rather
    // than silently doing nothing: a command that claims to check Markdown and does not is worse
    // than one that admits it cannot.
    report::info(
        "markdown: no formatter is configured in this repository, so nothing was checked. \
         `.editorconfig` records the intended settings (100 columns, LF, final newline).",
    );
    Ok(())
}
