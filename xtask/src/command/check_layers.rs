// SPDX-License-Identifier: MIT OR Apache-2.0

//! `cargo xtask check-layers` — enforce `docs/ARCHITECTURE.md` §2.1 against the real graph.

use std::collections::BTreeSet;

use anyhow::{Context as _, Result};
use cargo_metadata::{DependencyKind, MetadataCommand};

use crate::context::Context;
use crate::layers::{self, DependencyGraph, Edge, EdgeKind, LayerPolicy};
use crate::report;

/// Arguments for `check-layers`.
///
/// `Copy` because it is a bag of flags: the subcommand signature takes it by value, and a
/// by-value argument that is never consumed is a lint.
#[derive(Debug, Clone, Copy, clap::Args)]
pub(crate) struct Args {
    /// Print the edges that were checked, including the ones that passed.
    #[arg(long)]
    pub(crate) show_graph: bool,
}

/// Read the workspace graph and the policy, and report every violation.
///
/// # Errors
///
/// Fails if `cargo metadata` cannot be run or parsed, if `layers.toml` is missing or invalid, or
/// if the graph violates the policy.
pub(crate) fn run(context: &Context, args: Args) -> Result<()> {
    let policy_path = context.path("layers.toml");
    let policy = LayerPolicy::load(&policy_path)?;

    let graph = workspace_graph(context)?;

    if args.show_graph {
        for edge in graph.edges() {
            report::info(&format!("{} -> {} ({})", edge.from, edge.to, edge.kind));
        }
    }

    let violations = layers::check_layers(&graph, &policy);
    if violations.is_empty() {
        report::info(&format!(
            "check-layers: {} workspace members, {} internal edges, no violations",
            graph.members().count(),
            graph.edges().len()
        ));
        return Ok(());
    }

    for violation in &violations {
        report::failure(&violation.to_string());
    }
    anyhow::bail!(
        "{} layer violation(s) against `{policy_path}`. The policy is the single source of truth \
         for the dependency rule; if the architecture has genuinely changed, change `layers.toml` \
         and `docs/ARCHITECTURE.md` together, in a commit that says why.",
        violations.len()
    )
}

/// Build the dependency graph of the workspace, restricted to workspace members.
///
/// Third-party dependencies are irrelevant here: the layer rule is about the shape of the
/// ecosystem, and `deny.toml` governs everything outside it.
///
/// # Errors
///
/// Fails if `cargo metadata` cannot be executed or its output cannot be interpreted.
fn workspace_graph(context: &Context) -> Result<DependencyGraph> {
    let manifest = context.path("Cargo.toml");
    let metadata = MetadataCommand::new()
        .manifest_path(manifest.as_std_path())
        .current_dir(context.workspace_root().as_std_path())
        .exec()
        .with_context(|| format!("running `cargo metadata` for `{manifest}`"))?;

    let members: Vec<String> = metadata
        .workspace_packages()
        .iter()
        .map(|package| package.name.to_string())
        .collect();

    let mut edges = Vec::new();
    for package in metadata.workspace_packages() {
        let enabled_by_default = default_features(package);

        for dependency in &package.dependencies {
            if !members.contains(&dependency.name) {
                continue;
            }
            let kind = match dependency.kind {
                DependencyKind::Development => EdgeKind::Dev,
                DependencyKind::Build => EdgeKind::Build,
                // `DependencyKind::Normal`, and any kind `cargo_metadata` gains later. Treating an
                // unrecognised kind as a runtime edge applies the strictest rule to it, which is
                // the safe direction for a check whose job is to refuse things.
                _ => EdgeKind::Normal,
            };

            // Optional *and* not enabled by default. Both halves matter: an optional dependency
            // that a default feature turns on is in the shipped artefact, and `layers.toml`'s one
            // conditional permission exists precisely to keep something out of it.
            let optional = dependency.optional
                && !enabled_by_default.contains(&dependency.name)
                && !enabled_by_default.contains(&format!("dep:{}", dependency.name));

            edges.push(Edge {
                from: package.name.to_string(),
                to: dependency.name.clone(),
                kind,
                optional,
            });
        }
    }

    Ok(DependencyGraph::new(members, edges))
}

/// Everything the `default` feature turns on, transitively.
///
/// Cargo's own resolution, in miniature: a feature may enable another feature, which may enable a
/// dependency. Following the chain is what distinguishes "optional" from "optional in name only".
fn default_features(package: &cargo_metadata::Package) -> BTreeSet<String> {
    let mut enabled = BTreeSet::new();
    let mut pending: Vec<String> = package.features.get("default").cloned().unwrap_or_default();

    while let Some(name) = pending.pop() {
        if !enabled.insert(name.clone()) {
            continue;
        }
        // `dep:foo` and `foo/bar` name a dependency rather than a feature of this package.
        let feature = name.split('/').next().unwrap_or(&name);
        if let Some(implied) = package.features.get(feature) {
            pending.extend(implied.iter().cloned());
        }
    }

    enabled
}
