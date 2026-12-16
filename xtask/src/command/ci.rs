// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask ci` — the local equivalent of the CI pipeline.
//!
//! The stages are the same checks `.github/workflows/ci.yml` runs, in the same order, cheapest
//! first, so that the fastest possible failure is also the most likely one. It fails fast: a
//! contributor who has broken formatting does not need to wait for a full test run to learn it.

use std::time::Instant;

use anyhow::Result;

use crate::context::Context;
use crate::report;
use crate::sh::Cmd;

/// Arguments for `ci`.
///
/// `Copy` because it is a bag of flags: the subcommand signature takes it by value, and a
/// by-value argument that is never consumed is a lint.
#[derive(Debug, Clone, Copy, clap::Args)]
pub(crate) struct Args {
    /// Run every stage even after one fails, and report the full list at the end.
    #[arg(long)]
    pub(crate) keep_going: bool,

    /// Skip the stages that need a tool installed separately (`cargo-deny`, `mdbook`).
    #[arg(long)]
    pub(crate) skip_external_tools: bool,
}

/// Run the pipeline.
///
/// # Errors
///
/// Fails if any stage fails, naming the stages that did.
pub(crate) fn run(context: &Context, args: Args) -> Result<()> {
    let started = Instant::now();
    let mut failed: Vec<&'static str> = Vec::new();

    for stage in stages(args) {
        report::step(stage.name, stage.description);
        let outcome = (stage.action)(context);
        if let Err(error) = outcome {
            report::failure(&format!("{}: {error}", stage.name));
            failed.push(stage.name);
            if !args.keep_going {
                break;
            }
        }
    }

    let elapsed = started.elapsed();
    if failed.is_empty() {
        report::info(&format!(
            "ci: all stages passed in {:.1}s",
            elapsed.as_secs_f64()
        ));
        return Ok(());
    }

    anyhow::bail!(
        "ci: {} of {} stage(s) failed after {:.1}s: {}. \
         The output of each failing stage is above, in the order the stages ran.",
        failed.len(),
        stages(args).len(),
        elapsed.as_secs_f64(),
        failed.join(", ")
    )
}

/// One pipeline stage.
#[derive(Debug)]
struct Stage {
    name: &'static str,
    description: &'static str,
    action: fn(&Context) -> Result<()>,
}

fn stages(args: Args) -> Vec<Stage> {
    let mut stages = vec![
        Stage {
            name: "fmt",
            description: "cargo fmt --all --check",
            action: fmt,
        },
        Stage {
            name: "clippy",
            description: "cargo clippy --workspace --all-targets --all-features -- -D warnings",
            action: clippy,
        },
        Stage {
            name: "test",
            description: "cargo test --workspace --all-features",
            action: test,
        },
        Stage {
            name: "no-default-features",
            description: "cargo check --workspace --no-default-features",
            action: no_default_features,
        },
        Stage {
            name: "features",
            description: "cargo clippy and cargo test over each crate's feature matrix",
            action: features,
        },
        Stage {
            name: "doc",
            description: "cargo doc --workspace --no-deps --all-features",
            action: doc,
        },
        Stage {
            name: "layers",
            description: "cargo xtask check-layers",
            action: layers,
        },
        Stage {
            name: "ls-handlers",
            description: "cargo xtask check-ls-handlers",
            action: ls_handlers,
        },
        Stage {
            name: "version-sync",
            description: "cargo xtask release check",
            action: super::release::check,
        },
    ];

    if !args.skip_external_tools {
        stages.push(Stage {
            name: "deny",
            description: "cargo deny check",
            action: deny,
        });
        stages.push(Stage {
            name: "book",
            description: "mdbook build docs/book",
            action: book,
        });
    }

    stages
}

fn fmt(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args(["fmt", "--all", "--check"])
        .next_step("run `cargo xtask fmt` to apply the formatting, then commit the result")
        .run()?;
    Ok(())
}

fn clippy(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args([
            "clippy",
            "--workspace",
            "--all-targets",
            "--all-features",
            "--",
            "-D",
            "warnings",
        ])
        .next_step(
            "fix the lints above. If one is genuinely wrong, silence it at the narrowest possible \
             scope with a comment saying why (docs/CONVENTIONS.md §1.1)",
        )
        .run()?;
    Ok(())
}

fn test(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args(["test", "--workspace", "--all-features"])
        .next_step("read the failing assertions above")
        .run()?;
    Ok(())
}

fn no_default_features(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args(["check", "--workspace", "--no-default-features"])
        .next_step(
            "feature flags are additive and `--no-default-features` must build \
             (docs/CONVENTIONS.md §1.5)",
        )
        .run()?;
    Ok(())
}

/// The crates whose feature matrix the `features` stage walks, with their features.
///
/// One entry per crate that has any. `--workspace --features` cannot express this: a feature
/// combination is a property of one crate's manifest, and Cargo's workspace feature unification would
/// silently enable a feature the crate under test did not ask for.
///
/// The combinations are: nothing, each feature alone, and everything. That is what
/// `.github/workflows/ci.yml`'s `features` job runs, and it catches the two failures that actually
/// happen — an item used behind one feature and defined behind another, and a `cfg` that only compiles
/// when its neighbour is also on. The full power set would be exponentially many runs to catch
/// interactions that additive features do not have.
const FEATURE_MATRIX: &[(&str, &[&str])] = &[
    ("lilycore", &["serde", "async", "watch", "schema", "json"]),
    ("lilytool", &["serde"]),
    // `fixtures` is the group that carries `lilyfixtures`. Building without it is what proves the
    // shipped binary has no test support in it, which is the condition `layers.toml` permits the
    // dependency under; building with it is what checks the group compiles at all.
    ("lilyforge-cli", &["fixtures"]),
];

fn features(context: &Context) -> Result<()> {
    for (crate_name, features) in FEATURE_MATRIX {
        let mut combinations: Vec<String> = vec![String::new()];
        combinations.extend(features.iter().map(|feature| (*feature).to_owned()));
        combinations.push(features.join(","));

        for combination in combinations {
            let label = if combination.is_empty() {
                "no features".to_owned()
            } else {
                combination.clone()
            };
            report::info(&format!("features: {crate_name} [{label}]"));

            Cmd::new(context, "cargo")
                .args([
                    "clippy",
                    "--package",
                    crate_name,
                    "--all-targets",
                    "--no-default-features",
                    "--features",
                    &combination,
                    "--",
                    "-D",
                    "warnings",
                ])
                .next_step(
                    "an item is used behind one feature and defined behind another, or a `cfg` is \
                     missing (docs/CONVENTIONS.md §1.5)",
                )
                .run()?;

            Cmd::new(context, "cargo")
                .args([
                    "test",
                    "--package",
                    crate_name,
                    "--no-default-features",
                    "--features",
                    &combination,
                ])
                .next_step("a test is behind the wrong `cfg`, or the feature changes behaviour")
                .run()?;
        }
    }
    Ok(())
}

fn doc(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args(["doc", "--workspace", "--no-deps", "--all-features"])
        .env("RUSTDOCFLAGS", "-D warnings")
        .next_step("fix the broken intra-doc links or missing documentation above")
        .run()?;
    Ok(())
}

fn layers(context: &Context) -> Result<()> {
    super::check_layers::run(context, super::check_layers::Args { show_graph: false })
}

fn ls_handlers(context: &Context) -> Result<()> {
    super::check_ls_handlers::run(context, super::check_ls_handlers::Args {})
}

fn deny(context: &Context) -> Result<()> {
    Cmd::new(context, "cargo")
        .args(["deny", "check"])
        .next_step(
            "install with `cargo install cargo-deny --locked` if it is missing; otherwise resolve \
             the licence, advisory, ban or source finding above (deny.toml)",
        )
        .run()?;
    Ok(())
}

fn book(context: &Context) -> Result<()> {
    Cmd::new(context, "mdbook")
        .args(["build", "docs/book"])
        .next_step("install with `cargo install mdbook --locked` if it is missing")
        .run()?;
    Ok(())
}
