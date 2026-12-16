// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask docs` — build the API reference and the manual.
//!
//! The two are separate artefacts that link to each other: rustdoc is the API reference, the
//! mdBook under `docs/book/` is the user- and developer-facing manual (`docs/CONVENTIONS.md` §5).

use anyhow::Result;

use crate::context::Context;
use crate::report;
use crate::sh::Cmd;

/// Arguments for `docs`.
///
/// `Copy` because it is a bag of flags: the subcommand signature takes it by value, and a
/// by-value argument that is never consumed is a lint.
#[derive(Debug, Clone, Copy, clap::Args)]
pub(crate) struct Args {
    /// Open the rustdoc index in a browser once it is built.
    #[arg(long)]
    pub(crate) open: bool,
}

/// Build both, then report where the output landed.
///
/// # Errors
///
/// Fails if rustdoc emits a warning, if `mdbook` is not installed, or if the book does not build.
pub(crate) fn run(context: &Context, args: Args) -> Result<()> {
    report::step("docs", "cargo doc --workspace --no-deps --all-features");
    let mut doc = Cmd::new(context, "cargo")
        .args(["doc", "--workspace", "--no-deps", "--all-features"])
        // The same setting CI uses: a broken intra-doc link is a defect in the documentation, and
        // the documentation is part of the contract.
        .env("RUSTDOCFLAGS", "-D warnings")
        .next_step("fix the broken intra-doc links or missing documentation above");
    if args.open {
        doc = doc.args(["--open"]);
    }
    doc.run()?;

    report::step("docs", "mdbook build docs/book");
    Cmd::new(context, "mdbook")
        .args(["build", "docs/book"])
        .next_step("install with `cargo install mdbook --locked` if it is missing")
        .run()?;

    report::info(&format!(
        "rustdoc: {}",
        context.path("target/doc/index.html")
    ));
    report::info(&format!(
        "mdbook:  {}",
        context.path("docs/book/book/index.html")
    ));
    Ok(())
}
