// SPDX-License-Identifier: MIT OR Apache-2.0

//! The layer check: mechanical enforcement of `docs/ARCHITECTURE.md` §2.1.
//!
//! Cargo rejects a dependency cycle. It has no notion of layers, so it will happily compile a
//! workspace in which `lilycore` depends on `lilyls` — the exact failure the architecture is
//! designed to prevent, and one that is invisible in a diff that adds a single line to a manifest.
//!
//! The rule is declared in `layers.toml` and read here. [`check_layers`] is a pure function over a
//! [`DependencyGraph`] and a [`LayerPolicy`], so the interesting cases can be tested against
//! graphs written by hand rather than by constructing a workspace that violates its own rules.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use anyhow::{Context as _, Result};
use camino::Utf8Path;
use serde::Deserialize;

/// How one crate depends on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum EdgeKind {
    /// A `[dependencies]` entry: the edge exists in shipped code.
    Normal,
    /// A `[dev-dependencies]` entry: the edge exists only when building tests and examples.
    Dev,
    /// A `[build-dependencies]` entry.
    Build,
}

impl fmt::Display for EdgeKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Normal => "dependency",
            Self::Dev => "dev-dependency",
            Self::Build => "build-dependency",
        })
    }
}

/// One dependency edge between two workspace members.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Edge {
    /// The crate that declares the dependency.
    pub(crate) from: String,
    /// The crate depended upon.
    pub(crate) to: String,
    /// Which manifest section the edge came from.
    pub(crate) kind: EdgeKind,
    /// Whether the edge is `optional = true` **and** no default feature turns it on.
    ///
    /// Both halves are needed for the distinction to mean anything: an optional dependency that a
    /// default feature enables is in the shipped artefact, and calling it optional would be a
    /// technicality rather than a fact. See [`PermittedEdge`].
    pub(crate) optional: bool,
}

/// The workspace members and the edges between them.
///
/// Constructible from `cargo metadata` (see `command::check_layers`) and, in tests, from a
/// literal.
#[derive(Debug, Clone, Default)]
pub(crate) struct DependencyGraph {
    members: BTreeSet<String>,
    edges: Vec<Edge>,
}

impl DependencyGraph {
    /// Build a graph from a member list and an edge list.
    pub(crate) fn new(
        members: impl IntoIterator<Item = String>,
        edges: impl IntoIterator<Item = Edge>,
    ) -> Self {
        Self {
            members: members.into_iter().collect(),
            edges: edges.into_iter().collect(),
        }
    }

    /// The workspace members, sorted.
    pub(crate) fn members(&self) -> impl Iterator<Item = &str> {
        self.members.iter().map(String::as_str)
    }

    /// The edges, in the order they were supplied.
    pub(crate) fn edges(&self) -> &[Edge] {
        &self.edges
    }
}

/// An edge that would otherwise be refused, permitted by name.
///
/// The counterpart of [`ForbiddenEdge`], and used just as sparingly. Its only current instance is
/// `lilyforge-cli` -> `lilyfixtures`, and the reason is reproduced in full in `layers.toml`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PermittedEdge {
    /// The crate that declares the dependency.
    pub(crate) from: String,
    /// The crate it may depend on.
    pub(crate) to: String,
    /// Whether the permission holds only for an optional, non-default dependency.
    ///
    /// `true` for the one that exists, because what the rule it relaxes protects is that test
    /// support never reaches a shipped artefact — and an optional dependency outside the default
    /// feature set does not.
    #[serde(default)]
    pub(crate) requires_optional: bool,
    /// Why, in full. Reproduced verbatim wherever this rule is explained.
    pub(crate) reason: String,
}

/// A prohibited edge that the rank rule alone cannot express.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ForbiddenEdge {
    /// The crate that must not declare the dependency.
    pub(crate) from: String,
    /// The crate it must not depend on.
    pub(crate) to: String,
    /// Why, in full. Reproduced verbatim in the violation message: an engineer who hits this rule
    /// deserves the argument, not a rule number.
    pub(crate) reason: String,
}

/// The layer policy, deserialised from `layers.toml`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LayerPolicy {
    /// Rank names, lowest first.
    layers: Vec<String>,
    /// Crate name to rank name.
    assignment: BTreeMap<String, String>,
    #[serde(default)]
    excluded: Excluded,
    #[serde(default)]
    exemptions: Exemptions,
    #[serde(default)]
    forbidden: Vec<ForbiddenEdge>,
    #[serde(default)]
    permitted: Vec<PermittedEdge>,
}

/// Members deliberately outside the layered architecture.
#[derive(Debug, Clone, Default, Deserialize)]
struct Excluded {
    #[serde(default)]
    members: BTreeSet<String>,
}

/// Narrow, named relaxations of the rank rule.
#[derive(Debug, Clone, Default, Deserialize)]
struct Exemptions {
    #[serde(default)]
    dev_dependency_from_any_rank: BTreeSet<String>,
}

impl LayerPolicy {
    /// Read the policy from a `layers.toml`.
    ///
    /// # Errors
    ///
    /// Fails if the file cannot be read, is not valid TOML, or assigns a crate to a rank that is
    /// not in `layers`.
    pub(crate) fn load(path: &Utf8Path) -> Result<Self> {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading the layer policy from `{path}`"))?;
        let policy: Self = toml::from_str(&text)
            .with_context(|| format!("parsing the layer policy in `{path}`"))?;
        policy.validate(path)?;
        Ok(policy)
    }

    fn validate(&self, path: &Utf8Path) -> Result<()> {
        anyhow::ensure!(
            !self.layers.is_empty(),
            "`{path}` declares no layers; the policy cannot rank anything"
        );
        for (crate_name, layer) in &self.assignment {
            anyhow::ensure!(
                self.layers.contains(layer),
                "`{path}` assigns `{crate_name}` to layer `{layer}`, which is not one of: {}",
                self.layers.join(", ")
            );
        }
        for forbidden in &self.forbidden {
            anyhow::ensure!(
                self.assignment.contains_key(&forbidden.from)
                    && self.assignment.contains_key(&forbidden.to),
                "`{path}` forbids `{}` -> `{}`, but one of them has no layer assignment",
                forbidden.from,
                forbidden.to
            );
        }
        Ok(())
    }

    /// The rank of a crate, or `None` if it has no assignment.
    fn rank(&self, crate_name: &str) -> Option<usize> {
        let layer = self.assignment.get(crate_name)?;
        self.layers.iter().position(|candidate| candidate == layer)
    }

    fn layer_of(&self, crate_name: &str) -> Option<&str> {
        self.assignment.get(crate_name).map(String::as_str)
    }

    fn is_excluded(&self, crate_name: &str) -> bool {
        self.excluded.members.contains(crate_name)
    }
}

/// One broken rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LayerViolation {
    /// A workspace member has neither a layer assignment nor an exclusion.
    Unplaced {
        /// The member in question.
        crate_name: String,
    },
    /// An edge points at a higher rank.
    Upward {
        /// The dependant.
        from: String,
        /// Its layer.
        from_layer: String,
        /// The dependency.
        to: String,
        /// Its layer.
        to_layer: String,
        /// Which manifest section declared it.
        kind: EdgeKind,
    },
    /// An edge named explicitly in the policy's `forbidden` list.
    Forbidden {
        /// The dependant.
        from: String,
        /// Its layer.
        from_layer: String,
        /// The dependency.
        to: String,
        /// Its layer.
        to_layer: String,
        /// Which manifest section declared it.
        kind: EdgeKind,
        /// The policy's stated reason.
        reason: String,
    },
    /// A dev-dependency-only crate used as a runtime dependency.
    RuntimeUseOfTestSupport {
        /// The dependant.
        from: String,
        /// The test-support crate.
        to: String,
    },
    /// A permitted edge whose permission is conditional, declared unconditionally.
    ///
    /// The permission for `lilyforge-cli` -> `lilyfixtures` holds only while the dependency is
    /// optional and outside the default feature set. Dropping either condition puts test support
    /// into the shipped binary, which is exactly what the rule it relaxes forbids.
    PermissionConditionUnmet {
        /// The dependant.
        from: String,
        /// The dependency.
        to: String,
        /// The policy's stated reason for the permission.
        reason: String,
    },
    /// A crate excluded from the architecture participating in it anyway.
    ExcludedEdge {
        /// The excluded member.
        from: String,
        /// What it depends on.
        to: String,
        /// Which manifest section declared it.
        kind: EdgeKind,
    },
    /// A cycle among the runtime edges.
    Cycle {
        /// The crates on the cycle, in order, with the first repeated at the end.
        path: Vec<String>,
    },
}

impl fmt::Display for LayerViolation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unplaced { crate_name } => write!(
                f,
                "`{crate_name}` is a workspace member but `layers.toml` neither assigns it a \
                 layer nor excludes it. Every crate has a place in the architecture; decide which."
            ),
            Self::Upward {
                from,
                from_layer,
                to,
                to_layer,
                kind,
            } => write!(
                f,
                "`{from}` ({from_layer}) declares a {kind} on `{to}` ({to_layer}): a crate may \
                 depend only on crates in its own layer or below (docs/ARCHITECTURE.md §2.1(2)). \
                 A lower layer needing something from a higher one indicates a misplaced \
                 responsibility, not a missing dependency."
            ),
            Self::Forbidden {
                from,
                from_layer,
                to,
                to_layer,
                kind,
                reason,
            } => write!(
                f,
                "`{from}` ({from_layer}) declares a {kind} on `{to}` ({to_layer}), which \
                 `layers.toml` forbids outright: {reason}"
            ),
            Self::RuntimeUseOfTestSupport { from, to } => write!(
                f,
                "`{from}` declares `{to}` as a normal dependency. `{to}` is test support and may \
                 appear only under [dev-dependencies] (docs/ARCHITECTURE.md §2.1(6))."
            ),
            Self::PermissionConditionUnmet { from, to, reason } => write!(
                f,
                "`{from}` declares `{to}` as a dependency that is not optional, or that a default \
                 feature enables. `layers.toml` permits this edge only while it is optional and \
                 outside the default feature set, because that is what keeps `{to}` out of the \
                 shipped artefact: {reason}"
            ),
            Self::ExcludedEdge { from, to, kind } => write!(
                f,
                "`{from}` is excluded from the layered architecture in `layers.toml` but declares \
                 a {kind} on the workspace member `{to}`. An excluded crate is automation, not \
                 part of the ecosystem; move the code or remove the exclusion."
            ),
            Self::Cycle { path } => write!(
                f,
                "dependency cycle: {}. The graph is acyclic, with no exceptions and no temporary \
                 cycles (docs/ARCHITECTURE.md §2.1(1)).",
                path.join(" -> ")
            ),
        }
    }
}

/// Check a dependency graph against a layer policy.
///
/// Returns **every** violation, not the first: a contributor who has moved a responsibility to the
/// wrong crate usually creates several edges at once, and fixing them one CI run at a time is
/// miserable.
#[must_use]
pub(crate) fn check_layers(graph: &DependencyGraph, policy: &LayerPolicy) -> Vec<LayerViolation> {
    let mut violations = Vec::new();

    for member in graph.members() {
        if !policy.is_excluded(member) && policy.rank(member).is_none() {
            violations.push(LayerViolation::Unplaced {
                crate_name: member.to_owned(),
            });
        }
    }

    for edge in graph.edges() {
        check_edge(policy, edge, &mut violations);
    }

    violations.extend(cycles(graph));
    violations
}

fn check_edge(policy: &LayerPolicy, edge: &Edge, violations: &mut Vec<LayerViolation>) {
    // Checked before the exclusion below, not after: an excluded member (`xtask`) still needs a
    // way to take a narrow, named dependency on the workspace, exactly as `lilyforge-cli` does on
    // `lilyfixtures` despite not being excluded itself. See `layers.toml`'s `xtask` -> `lilytool`
    // and `xtask` -> `lilyparse` entries for the one case that currently exists.
    if let Some(permitted) = policy
        .permitted
        .iter()
        .find(|rule| rule.from == edge.from && rule.to == edge.to)
    {
        // A dev-dependency needs no permission; the exemption below already covers it.
        if edge.kind == EdgeKind::Normal && permitted.requires_optional && !edge.optional {
            violations.push(LayerViolation::PermissionConditionUnmet {
                from: edge.from.clone(),
                to: edge.to.clone(),
                reason: permitted.reason.trim().to_owned(),
            });
        }
        return;
    }

    if policy.is_excluded(&edge.from) {
        violations.push(LayerViolation::ExcludedEdge {
            from: edge.from.clone(),
            to: edge.to.clone(),
            kind: edge.kind,
        });
        return;
    }

    let test_support = &policy.exemptions.dev_dependency_from_any_rank;
    if test_support.contains(&edge.to) {
        // A test-support crate is exempt from the rank rule under [dev-dependencies], and
        // forbidden entirely anywhere else.
        if edge.kind == EdgeKind::Normal {
            violations.push(LayerViolation::RuntimeUseOfTestSupport {
                from: edge.from.clone(),
                to: edge.to.clone(),
            });
        }
        return;
    }

    let (Some(from_layer), Some(to_layer)) =
        (policy.layer_of(&edge.from), policy.layer_of(&edge.to))
    else {
        // Reported once per crate as `Unplaced`; repeating it per edge adds noise.
        return;
    };

    if let Some(forbidden) = policy
        .forbidden
        .iter()
        .find(|rule| rule.from == edge.from && rule.to == edge.to)
    {
        violations.push(LayerViolation::Forbidden {
            from: edge.from.clone(),
            from_layer: from_layer.to_owned(),
            to: edge.to.clone(),
            to_layer: to_layer.to_owned(),
            kind: edge.kind,
            reason: forbidden.reason.trim().to_owned(),
        });
        return;
    }

    let (Some(from_rank), Some(to_rank)) = (policy.rank(&edge.from), policy.rank(&edge.to)) else {
        return;
    };
    if to_rank > from_rank {
        violations.push(LayerViolation::Upward {
            from: edge.from.clone(),
            from_layer: from_layer.to_owned(),
            to: edge.to.clone(),
            to_layer: to_layer.to_owned(),
            kind: edge.kind,
        });
    }
}

/// Find cycles among the runtime edges.
///
/// Dev-dependency edges are excluded: `a` dev-depending on `b` while `b` depends on `a` is a
/// normal and legal shape, and Cargo compiles it. Cargo itself rejects a runtime cycle, so this
/// pass can only fire on a graph that did not come from `cargo metadata` — which is precisely why
/// it is here, since a synthetic graph is how the check is tested.
fn cycles(graph: &DependencyGraph) -> Vec<LayerViolation> {
    let mut adjacency: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for edge in graph.edges() {
        if edge.kind == EdgeKind::Normal {
            adjacency
                .entry(&edge.from)
                .or_default()
                .push(edge.to.as_str());
        }
    }

    let mut found = Vec::new();
    let mut settled: BTreeSet<&str> = BTreeSet::new();
    let mut reported: BTreeSet<Vec<String>> = BTreeSet::new();

    for start in graph.members() {
        let mut stack: Vec<&str> = Vec::new();
        visit(
            start,
            &adjacency,
            &mut stack,
            &mut settled,
            &mut reported,
            &mut found,
        );
    }
    found
}

fn visit<'a>(
    node: &'a str,
    adjacency: &BTreeMap<&'a str, Vec<&'a str>>,
    stack: &mut Vec<&'a str>,
    settled: &mut BTreeSet<&'a str>,
    reported: &mut BTreeSet<Vec<String>>,
    found: &mut Vec<LayerViolation>,
) {
    if settled.contains(node) {
        return;
    }
    if let Some(position) = stack.iter().position(|entry| *entry == node) {
        let mut path: Vec<String> = stack[position..].iter().map(|s| (*s).to_owned()).collect();
        path.push(node.to_owned());
        // Normalise so that the same cycle discovered from a different entry point is reported
        // once. The rotation with the alphabetically first crate at the head is arbitrary but
        // stable, which is what a CI message needs.
        let canonical = canonicalise_cycle(&path);
        if reported.insert(canonical.clone()) {
            found.push(LayerViolation::Cycle { path: canonical });
        }
        return;
    }

    stack.push(node);
    for next in adjacency.get(node).into_iter().flatten() {
        visit(next, adjacency, stack, settled, reported, found);
    }
    stack.pop();
    settled.insert(node);
}

fn canonicalise_cycle(path: &[String]) -> Vec<String> {
    // `path` is `n0 -> n1 -> ... -> n0`; drop the repeated tail before rotating.
    let Some((_, body)) = path.split_last() else {
        return path.to_vec();
    };
    let Some(head) = body
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| a.cmp(b))
        .map(|(index, _)| index)
    else {
        return path.to_vec();
    };
    let mut rotated: Vec<String> = body[head..].to_vec();
    rotated.extend_from_slice(&body[..head]);
    let first = rotated[0].clone();
    rotated.push(first);
    rotated
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The real policy, so that the tests below exercise the rules the workspace actually ships
    /// rather than a convenient invention.
    fn policy() -> LayerPolicy {
        let path = Utf8Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("layers.toml");
        LayerPolicy::load(&path).unwrap()
    }

    fn edge(from: &str, to: &str, kind: EdgeKind) -> Edge {
        Edge {
            from: from.to_owned(),
            to: to.to_owned(),
            kind,
            optional: false,
        }
    }

    fn optional_edge(from: &str, to: &str) -> Edge {
        Edge {
            optional: true,
            ..edge(from, to, EdgeKind::Normal)
        }
    }

    fn graph(edges: Vec<Edge>) -> DependencyGraph {
        let members = [
            "lilycore",
            "lilytool",
            "lilyfixtures",
            "lilyproject",
            "lilyplay",
            "lilybuild",
            "lilyparse",
            "lilyls",
            "groblens",
            "grobtrace",
            "lilybridge",
            "lilyforge-cli",
            "lilyls-server",
            "lilyforge",
            "xtask",
        ]
        .into_iter()
        .map(str::to_owned);
        DependencyGraph::new(members, edges)
    }

    /// The graph `docs/ARCHITECTURE.md` §2 draws must pass unchanged.
    #[test]
    fn the_architecture_diagram_is_a_legal_graph() {
        let violations = check_layers(
            &graph(vec![
                edge("lilytool", "lilycore", EdgeKind::Normal),
                edge("lilyfixtures", "lilycore", EdgeKind::Normal),
                edge("lilyproject", "lilycore", EdgeKind::Normal),
                edge("lilyproject", "lilytool", EdgeKind::Normal),
                edge("lilybuild", "lilycore", EdgeKind::Normal),
                edge("lilybuild", "lilytool", EdgeKind::Normal),
                edge("lilybuild", "lilyproject", EdgeKind::Normal),
                edge("lilyparse", "lilycore", EdgeKind::Normal),
                edge("lilyparse", "lilytool", EdgeKind::Normal),
                edge("lilyls", "lilycore", EdgeKind::Normal),
                edge("lilyls", "lilyparse", EdgeKind::Normal),
                edge("lilyls", "lilybuild", EdgeKind::Normal),
                edge("lilyls", "lilyproject", EdgeKind::Normal),
                edge("groblens", "lilycore", EdgeKind::Normal),
                edge("groblens", "lilytool", EdgeKind::Normal),
                edge("groblens", "lilybuild", EdgeKind::Normal),
                edge("grobtrace", "lilycore", EdgeKind::Normal),
                edge("grobtrace", "lilybuild", EdgeKind::Normal),
                edge("grobtrace", "lilyparse", EdgeKind::Normal),
                edge("grobtrace", "groblens", EdgeKind::Normal),
                edge("lilybridge", "lilycore", EdgeKind::Normal),
                edge("lilybridge", "lilyproject", EdgeKind::Normal),
                edge("lilybridge", "lilybuild", EdgeKind::Normal),
                edge("lilybridge", "groblens", EdgeKind::Normal),
                edge("lilybridge", "grobtrace", EdgeKind::Normal),
                edge("lilybridge", "lilyplay", EdgeKind::Normal),
                edge("lilyls-server", "lilyls", EdgeKind::Normal),
                edge("lilyforge-cli", "lilybridge", EdgeKind::Normal),
                edge("lilyforge-cli", "lilyls", EdgeKind::Normal),
                edge("lilyforge-cli", "grobtrace", EdgeKind::Normal),
                edge("lilyforge-cli", "lilyplay", EdgeKind::Normal),
            ]),
            &policy(),
        );
        assert!(
            violations.is_empty(),
            "unexpected violations: {violations:?}"
        );
    }

    #[test]
    fn an_upward_dependency_names_both_crates_and_both_layers() {
        let violations = check_layers(
            &graph(vec![edge("lilycore", "lilyls", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        let message = violations[0].to_string();
        assert!(message.contains("`lilycore` (foundations)"), "{message}");
        assert!(message.contains("`lilyls` (services)"), "{message}");
        assert!(message.contains("own layer or below"), "{message}");
    }

    /// The load-bearing rule of the whole graph: `docs/ARCHITECTURE.md` §2.1(3).
    #[test]
    fn lilyparse_may_not_depend_on_lilybuild() {
        let violations = check_layers(
            &graph(vec![edge("lilyparse", "lilybuild", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        let message = violations[0].to_string();
        assert!(message.contains("`lilyparse` (domain)"), "{message}");
        assert!(message.contains("`lilybuild` (domain)"), "{message}");
        assert!(message.contains("forbids outright"), "{message}");
        // The policy's argument reaches the person who has to act on it.
        assert!(message.contains("meet in `lilyls`"), "{message}");
    }

    /// The same edge under `[dev-dependencies]` is still forbidden: the exemption in `layers.toml`
    /// names `lilyfixtures` and nothing else.
    #[test]
    fn the_forbidden_edge_is_forbidden_as_a_dev_dependency_too() {
        let violations = check_layers(
            &graph(vec![edge("lilyparse", "lilybuild", EdgeKind::Dev)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0].to_string().contains("dev-dependency"));
    }

    #[test]
    fn lilyfixtures_may_be_a_dev_dependency_of_anything() {
        let violations = check_layers(
            &graph(vec![
                edge("lilycore", "lilyfixtures", EdgeKind::Dev),
                edge("lilyforge-cli", "lilyfixtures", EdgeKind::Dev),
                edge("groblens", "lilyfixtures", EdgeKind::Dev),
            ]),
            &policy(),
        );
        assert!(
            violations.is_empty(),
            "unexpected violations: {violations:?}"
        );
    }

    /// The one named permission, and the condition it holds under.
    ///
    /// `apps/lilyforge-cli` needs `lilyfixtures` at run time for its `fixtures` command group, and
    /// may have it only while the dependency is optional and outside the default feature set — so
    /// that a plain `cargo build` still produces a binary with no test support in it.
    #[test]
    fn the_cli_may_depend_on_lilyfixtures_only_optionally() {
        let permitted = check_layers(
            &graph(vec![optional_edge("lilyforge-cli", "lilyfixtures")]),
            &policy(),
        );
        assert!(permitted.is_empty(), "unexpected violations: {permitted:?}");

        let refused = check_layers(
            &graph(vec![edge(
                "lilyforge-cli",
                "lilyfixtures",
                EdgeKind::Normal,
            )]),
            &policy(),
        );
        assert_eq!(refused.len(), 1, "{refused:?}");
        let message = refused[0].to_string();
        assert!(message.contains("not optional"), "{message}");
        assert!(message.contains("shipped artefact"), "{message}");
    }

    /// The permission is for one edge and is not a general relaxation.
    #[test]
    fn no_other_crate_may_depend_on_lilyfixtures_even_optionally() {
        let violations = check_layers(
            &graph(vec![optional_edge("lilyls", "lilyfixtures")]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0]
            .to_string()
            .contains("`lilyls` declares `lilyfixtures` as a normal dependency"));
    }

    #[test]
    fn lilyfixtures_may_not_be_a_runtime_dependency() {
        let violations = check_layers(
            &graph(vec![edge("lilyls", "lilyfixtures", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        let message = violations[0].to_string();
        assert!(
            message.contains("`lilyls` declares `lilyfixtures` as a normal dependency"),
            "{message}"
        );
        assert!(message.contains("[dev-dependencies]"), "{message}");
    }

    #[test]
    fn applications_are_leaves() {
        let violations = check_layers(
            &graph(vec![edge("lilybridge", "lilyforge-cli", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        let message = violations[0].to_string();
        assert!(message.contains("`lilybridge` (boundary)"), "{message}");
        assert!(
            message.contains("`lilyforge-cli` (applications)"),
            "{message}"
        );
    }

    #[test]
    fn xtask_may_not_join_the_ecosystem_graph() {
        // `lilyproject`, not `lilycore`: the semantic model made `lilycore` one of the two named
        // exceptions below, so this test now asserts the general rule against a crate that is
        // still refused.
        let violations = check_layers(
            &graph(vec![edge("xtask", "lilyproject", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0]
            .to_string()
            .contains("excluded from the layered architecture"));
    }

    /// The named exceptions: `gen-builtins` needs `lilytool` for toolchain
    /// discovery, `lilyparse` for the `BuiltinDb` schema types it serialises, and `lilycore`
    /// because `lilytool`'s own public API is written in terms of it.
    #[test]
    fn xtask_may_depend_on_lilytool_lilyparse_and_lilycore_by_name() {
        let violations = check_layers(
            &graph(vec![
                edge("xtask", "lilytool", EdgeKind::Normal),
                edge("xtask", "lilyparse", EdgeKind::Normal),
                edge("xtask", "lilycore", EdgeKind::Normal),
            ]),
            &policy(),
        );
        assert!(
            violations.is_empty(),
            "unexpected violations: {violations:?}"
        );
    }

    /// The permission is for those two crates only; anything else is still refused.
    #[test]
    fn xtask_may_not_depend_on_a_third_workspace_crate() {
        let violations = check_layers(
            &graph(vec![edge("xtask", "lilybuild", EdgeKind::Normal)]),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0]
            .to_string()
            .contains("excluded from the layered architecture"));
    }

    #[test]
    fn a_cycle_is_reported_once_with_its_path() {
        let violations = check_layers(
            &graph(vec![
                edge("groblens", "grobtrace", EdgeKind::Normal),
                edge("grobtrace", "groblens", EdgeKind::Normal),
            ]),
            &policy(),
        );
        let cycles: Vec<_> = violations
            .iter()
            .filter(|violation| matches!(violation, LayerViolation::Cycle { .. }))
            .collect();
        assert_eq!(cycles.len(), 1, "{violations:?}");
        assert_eq!(
            cycles[0].to_string(),
            "dependency cycle: groblens -> grobtrace -> groblens. The graph is acyclic, with no \
             exceptions and no temporary cycles (docs/ARCHITECTURE.md §2.1(1))."
        );
    }

    #[test]
    fn every_violation_is_reported_not_just_the_first() {
        let violations = check_layers(
            &graph(vec![
                edge("lilycore", "lilyls", EdgeKind::Normal),
                edge("lilyparse", "lilybuild", EdgeKind::Normal),
                edge("lilytool", "lilyproject", EdgeKind::Normal),
            ]),
            &policy(),
        );
        assert_eq!(violations.len(), 3, "{violations:?}");
    }

    #[test]
    fn a_new_crate_must_be_placed_in_the_architecture() {
        let violations = check_layers(
            &DependencyGraph::new(["lilyquux".to_owned()], []),
            &policy(),
        );
        assert_eq!(violations.len(), 1, "{violations:?}");
        assert!(violations[0]
            .to_string()
            .contains("neither assigns it a layer nor excludes it"));
    }

    /// Every member of the real workspace is placed, and every crate `layers.toml` names is a real
    /// member. A policy that has drifted from the workspace enforces nothing.
    #[test]
    fn the_policy_covers_exactly_the_workspace_members() {
        let policy = policy();
        let known: BTreeSet<&str> = policy
            .assignment
            .keys()
            .map(String::as_str)
            .chain(policy.excluded.members.iter().map(String::as_str))
            .collect();
        let workspace = graph(vec![]);
        let members: BTreeSet<&str> = workspace.members().collect();
        assert_eq!(known, members);
    }
}
