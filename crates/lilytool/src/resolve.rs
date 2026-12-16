// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which LilyPond a build uses, at which scope somebody said so, and **why**.
//!
//! # Why this is a module and not a method
//!
//! [`ToolchainRegistry::select`](crate::registry::ToolchainRegistry::select) answers "the newest
//! installation satisfying this requirement". That is the last of five precedence layers, not the
//! whole question. The four above it — a one-build override, a target binding, a project or
//! workspace default, a user default — are *configuration*, and `lilytool` has no opinion about
//! where configuration is stored. So this module takes the already-read bindings as an argument
//! and computes the answer as a pure function, which is what lets the IDE and the CLI produce the
//! same explanation from the same inputs instead of two similar ones.
//!
//! # The explanation is the point
//!
//! [`ToolchainResolution::steps`] records every layer that was consulted, in order, with what it
//! said — including the layers that said nothing. That list *is* the **Why this LilyPond?**
//! answer, and computing it costs nothing extra because resolution has to walk the layers anyway.
//!
//! Two rules the type enforces rather than documents:
//!
//! - **A binding names a path, never a version.** Selecting by version string alone would silently
//!   change which binary a project builds with the moment another 2.26 appeared on the machine.
//!   [`ScopedBinding::binary`] is a path; the version requirement is a separate input used for
//!   compatibility reporting and for the automatic fallback.
//! - **An unresolved binding is never hidden by a fallback.** If a layer names a path that is not
//!   a usable installation, that fact is a [`StepOutcome::Unresolved`] step in the chain and
//!   [`ToolchainResolution::has_unresolved_binding`] is true, whatever the lower layers then
//!   produce.

use crate::identify::{LilyPondVersion, Toolchain};
use crate::registry::{ToolchainRegistry, VersionRequirement};
use lilycore::vfs::VfsPath;

/// Where a toolchain binding was expressed, in descending precedence.
///
/// # Why four and not five
///
/// There are five precedence layers. The fifth, automatic discovery, is not a *binding* — nobody
/// expressed it — so it is [`SelectionOrigin::AutomaticFallback`] rather than a scope. That leaves
/// four, because the workspace default and the project default are one layer: with one project open
/// per window the project root *is* the workspace root, so a separate project scope would be a
/// second name for the same file. [`lilycore::config::ConfigLayer`] keeps a distinct `Project`
/// layer for the day a shell opens several projects at once; this enum deliberately does not
/// anticipate it with a variant nothing ever sets.
///
/// # Why no binding lives in the manifest
///
/// A binding names a **path on this machine**. `lilyforge.toml` is shared with collaborators and
/// checked into version control, so a toolchain path there would be wrong for everyone but its
/// author. Every scope below is configuration, not manifest.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum BindingScope {
    /// One build only: a command or Build Manager override that mutates nothing.
    Session,
    /// A particular build target within the open project.
    Target,
    /// The open project's own configuration, shared by every target in it.
    Workspace,
    /// The user's own default, across every project.
    User,
}

impl BindingScope {
    /// Every scope, in descending precedence — the order [`resolve`] walks them in.
    pub const ALL: [Self; 4] = [Self::Session, Self::Target, Self::Workspace, Self::User];

    /// The scope's stable name, as configuration and `--json` spell it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Target => "target",
            Self::Workspace => "workspace",
            Self::User => "user",
        }
    }

    /// Parse the stable name. `None` for anything else.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|scope| scope.name() == text)
    }

    /// Whether a binding at this scope is written to a file at all. A session override is not.
    #[must_use]
    pub const fn is_persistent(self) -> bool {
        !matches!(self, Self::Session)
    }

    /// A phrase naming this scope, for a report a person reads.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Session => "an override for this build only",
            Self::Target => "this build target's own binding",
            Self::Workspace => "the project's default",
            Self::User => "your user default",
        }
    }
}

impl std::fmt::Display for BindingScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// One binding: a scope, and the path it names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedBinding {
    /// Which layer expressed it.
    pub scope: BindingScope,
    /// Exactly what was configured, before canonicalisation — so a report can say what the user
    /// wrote, not only what it resolved to.
    pub binary: String,
}

impl ScopedBinding {
    /// A binding at `scope` naming `binary`.
    #[must_use]
    pub fn new(scope: BindingScope, binary: impl Into<String>) -> Self {
        Self {
            scope,
            binary: binary.into(),
        }
    }
}

/// How an installation's **version** stands against what a project asked for.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionVerdict {
    /// Satisfies the requirement exactly.
    Compatible,
    /// Satisfies the requirement and is newer than it asks for — normal, and worth saying, because
    /// LilyPond's own convention is that newer releases read older files.
    Newer {
        /// What the project asked for.
        required: String,
    },
    /// Older than the requirement: this installation cannot build the project as written.
    Older {
        /// What the project asked for.
        required: String,
        /// What this installation is.
        found: String,
    },
}

impl VersionVerdict {
    /// Whether the requirement is met.
    #[must_use]
    pub const fn is_satisfied(&self) -> bool {
        matches!(self, Self::Compatible | Self::Newer { .. })
    }
}

/// How an installation stands against what a project asked for.
///
/// Computed, never cached: it depends on the *project*, and one registry serves many.
///
/// # Why the version and the capabilities are two fields
///
/// They are two different facts and a user acts on them differently: an older LilyPond means "this
/// project needs a newer one", while a missing `-d` option means "this build of LilyPond was
/// compiled without something LilyForge uses". Folding them into one enum would make whichever was
/// checked first hide the other.
///
/// **Only the version decides selection.** [`resolve`] skips a binding whose version does not
/// satisfy the requirement and keeps one whose capabilities are incomplete, reporting the
/// shortfall — which is exactly what
/// [`ToolchainRegistry::select`](crate::registry::ToolchainRegistry::select) has always done, so
/// adding this explanation never changes which installation a project resolves to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub struct Compatibility {
    /// The version comparison.
    pub version: VersionVerdict,
    /// `-d` options LilyForge depends on that this installation does not accept. Empty is the
    /// ordinary case.
    pub missing_capabilities: Vec<String>,
}

impl Compatibility {
    /// Whether a build could use this installation at all: its version satisfies the requirement.
    #[must_use]
    pub const fn is_usable(&self) -> bool {
        self.version.is_satisfied()
    }

    /// Whether everything is in order — the version satisfies the requirement *and* nothing is
    /// missing.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.is_usable() && self.missing_capabilities.is_empty()
    }

    /// How `toolchain` stands against `requirement`.
    #[must_use]
    pub fn of(toolchain: &Toolchain, requirement: &VersionRequirement) -> Self {
        let asked_for: Option<LilyPondVersion> = match requirement {
            VersionRequirement::Exact(version) | VersionRequirement::AtLeast(version) => {
                Some(*version)
            }
            VersionRequirement::Newest => None,
        };
        let version = if requirement.is_satisfied_by(toolchain.version()) {
            match asked_for {
                Some(version) if toolchain.version() > version => VersionVerdict::Newer {
                    required: requirement.to_string(),
                },
                _ => VersionVerdict::Compatible,
            }
        } else {
            VersionVerdict::Older {
                required: requirement.to_string(),
                found: toolchain.version().to_string(),
            }
        };

        Self {
            version,
            missing_capabilities: toolchain
                .capabilities()
                .missing_required_options()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        }
    }
}

/// What one precedence layer contributed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    /// Nobody configured this layer.
    NotConfigured,
    /// This layer named a path that is not a usable installation — the case that must never be
    /// silently replaced by a lower layer.
    Unresolved {
        /// Why, in words.
        reason: String,
    },
    /// This layer named a usable installation that cannot build this project.
    Incompatible {
        /// How it fails.
        compatibility: Compatibility,
    },
    /// This layer's installation was chosen.
    Selected,
    /// This layer was never reached, because a higher-precedence one had already decided.
    NotReached,
}

/// One line of the **Why this LilyPond?** explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolutionStep {
    /// The scope this step describes, or `None` for the automatic-discovery fallback.
    pub scope: Option<BindingScope>,
    /// The path the layer named, when it named one.
    pub binary: Option<String>,
    /// What happened.
    pub outcome: StepOutcome,
}

/// Why the selected installation was selected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionOrigin {
    /// A binding at this scope named it.
    Binding(BindingScope),
    /// Nobody bound anything; automatic discovery's newest compatible installation was used.
    ///
    /// Permitted, and always visible as a fallback rather than presented as a choice.
    AutomaticFallback,
    /// Nothing was selected.
    None,
}

/// The whole answer: what was chosen, why, and what every layer said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainResolution {
    /// The installation to build with, if there is one.
    pub selected: Option<Toolchain>,
    /// Why.
    pub origin: SelectionOrigin,
    /// Every layer, in descending precedence.
    pub steps: Vec<ResolutionStep>,
    /// The requirement resolution was performed against, for a report that wants to restate it.
    pub requirement: VersionRequirement,
}

impl ToolchainResolution {
    /// Whether some layer named a path that could not be resolved.
    ///
    /// True even when a lower layer then supplied a usable installation: that is exactly the state
    /// a user has to be told about, because their pinned installation is not the one being used.
    #[must_use]
    pub fn has_unresolved_binding(&self) -> bool {
        self.steps
            .iter()
            .any(|step| matches!(step.outcome, StepOutcome::Unresolved { .. }))
    }

    /// The scopes that named a path that could not be resolved, with the reason.
    #[must_use]
    pub fn unresolved(&self) -> Vec<(Option<BindingScope>, &str)> {
        self.steps
            .iter()
            .filter_map(|step| match &step.outcome {
                StepOutcome::Unresolved { reason } => Some((step.scope, reason.as_str())),
                _ => None,
            })
            .collect()
    }

    /// Whether the selection came from automatic discovery rather than from anything anybody said.
    #[must_use]
    pub const fn is_fallback(&self) -> bool {
        matches!(self.origin, SelectionOrigin::AutomaticFallback)
    }
}

/// Resolve which installation to use.
///
/// Walks [`BindingScope::ALL`] in descending precedence. The first binding that names a usable,
/// compatible installation wins. A binding that names nothing usable is recorded as
/// [`StepOutcome::Unresolved`] and the walk **continues** — layer fall-through is the documented
/// design — but the unresolved step stays in the chain, so the caller can report that the
/// installation actually used is a fallback rather than the one that was asked for.
///
/// With no binding anywhere, the result is
/// [`ToolchainRegistry::select`](crate::registry::ToolchainRegistry::select)'s answer for
/// `requirement`, marked [`SelectionOrigin::AutomaticFallback`].
///
/// Pure: no I/O, no process spawn. Everything it needs has already been discovered.
#[must_use]
pub fn resolve(
    registry: &ToolchainRegistry,
    bindings: &[ScopedBinding],
    requirement: &VersionRequirement,
) -> ToolchainResolution {
    let mut steps = Vec::with_capacity(BindingScope::ALL.len() + 1);
    let mut selected: Option<(Toolchain, BindingScope)> = None;

    for scope in BindingScope::ALL {
        let Some(binding) = bindings.iter().find(|binding| binding.scope == scope) else {
            steps.push(ResolutionStep {
                scope: Some(scope),
                binary: None,
                outcome: StepOutcome::NotConfigured,
            });
            continue;
        };

        if selected.is_some() {
            steps.push(ResolutionStep {
                scope: Some(scope),
                binary: Some(binding.binary.clone()),
                outcome: StepOutcome::NotReached,
            });
            continue;
        }

        let outcome = match lookup(registry, &binding.binary) {
            None => StepOutcome::Unresolved {
                reason: unresolved_reason(registry, &binding.binary),
            },
            Some(toolchain) => {
                let compatibility = Compatibility::of(toolchain, requirement);
                if compatibility.is_usable() {
                    selected = Some((toolchain.clone(), scope));
                    StepOutcome::Selected
                } else {
                    StepOutcome::Incompatible { compatibility }
                }
            }
        };
        steps.push(ResolutionStep {
            scope: Some(scope),
            binary: Some(binding.binary.clone()),
            outcome,
        });
    }

    let (selected, origin) = match selected {
        Some((toolchain, scope)) => {
            steps.push(ResolutionStep {
                scope: None,
                binary: None,
                outcome: StepOutcome::NotReached,
            });
            (Some(toolchain), SelectionOrigin::Binding(scope))
        }
        None => {
            if let Some(toolchain) = registry.select(requirement) {
                steps.push(ResolutionStep {
                    scope: None,
                    binary: Some(toolchain.binary().as_str().to_owned()),
                    outcome: StepOutcome::Selected,
                });
                (Some(toolchain.clone()), SelectionOrigin::AutomaticFallback)
            } else {
                steps.push(ResolutionStep {
                    scope: None,
                    binary: None,
                    outcome: StepOutcome::Unresolved {
                        reason: format!("no discovered installation satisfies `{requirement}`"),
                    },
                });
                (None, SelectionOrigin::None)
            }
        }
    };

    ToolchainResolution {
        selected,
        origin,
        steps,
        requirement: requirement.clone(),
    }
}

/// Find the installation a binding names, matching on the canonical path so that a binding written
/// as a symlink finds the installation discovered behind it.
fn lookup<'registry>(
    registry: &'registry ToolchainRegistry,
    binary: &str,
) -> Option<&'registry Toolchain> {
    let path = VfsPath::new(binary).ok()?;
    if let Some(found) = registry.by_path(&path) {
        return Some(found);
    }
    let canonical = crate::registration::canonical_binary(&path);
    registry
        .all()
        .iter()
        .find(|toolchain| crate::registration::canonical_binary(toolchain.binary()) == canonical)
}

/// Why a binding did not resolve, preferring discovery's own words where discovery has some.
fn unresolved_reason(registry: &ToolchainRegistry, binary: &str) -> String {
    if let Some(unresolved) = registry
        .unresolved()
        .iter()
        .find(|entry| entry.value == binary)
    {
        return unresolved.reason.clone();
    }
    if let Some(rejected) = registry
        .rejected()
        .iter()
        .find(|entry| entry.path.as_str() == binary)
    {
        return rejected.reason.clone();
    }
    format!("`{binary}` is not a known LilyPond installation")
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::discovery::DiscoverySource;

    fn registry(entries: &[(&str, LilyPondVersion)]) -> ToolchainRegistry {
        let mut registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        registry.insert_all(entries.iter().map(|(binary, version)| {
            Toolchain::synthetic(binary, *version, DiscoverySource::Path)
        }));
        registry
    }

    fn version(major: u16, minor: u16) -> LilyPondVersion {
        LilyPondVersion::new(major, minor, 0)
    }

    #[test]
    fn with_no_binding_at_all_the_answer_is_a_visible_fallback() {
        let registry = registry(&[("/a/lilypond", version(2, 26))]);
        let resolution = resolve(&registry, &[], &VersionRequirement::Newest);

        assert!(resolution.is_fallback());
        assert_eq!(
            resolution.selected.as_ref().map(Toolchain::version),
            Some(version(2, 26))
        );
        assert!(!resolution.has_unresolved_binding());
    }

    #[test]
    fn the_highest_precedence_binding_wins_and_the_rest_are_not_reached() {
        let registry = registry(&[
            ("/a/lilypond", version(2, 26)),
            ("/b/lilypond", version(2, 24)),
        ]);
        let resolution = resolve(
            &registry,
            &[
                ScopedBinding::new(BindingScope::User, "/a/lilypond"),
                ScopedBinding::new(BindingScope::Session, "/b/lilypond"),
            ],
            &VersionRequirement::Newest,
        );

        assert_eq!(
            resolution.origin,
            SelectionOrigin::Binding(BindingScope::Session)
        );
        assert_eq!(
            resolution.selected.as_ref().map(Toolchain::version),
            Some(version(2, 24))
        );
        let user_step = resolution
            .steps
            .iter()
            .find(|step| step.scope == Some(BindingScope::User))
            .unwrap();
        assert_eq!(user_step.outcome, StepOutcome::NotReached);
    }

    /// At the resolution layer, a binding that names nothing must stay visible even though the
    /// fall-through still produces a usable installation.
    #[test]
    fn an_unresolvable_binding_is_reported_even_when_a_lower_layer_supplies_a_toolchain() {
        let registry = registry(&[("/real/lilypond", version(2, 26))]);
        let resolution = resolve(
            &registry,
            &[
                ScopedBinding::new(BindingScope::Workspace, "/gone/lilypond"),
                ScopedBinding::new(BindingScope::User, "/real/lilypond"),
            ],
            &VersionRequirement::Newest,
        );

        assert!(resolution.has_unresolved_binding());
        assert_eq!(
            resolution.origin,
            SelectionOrigin::Binding(BindingScope::User)
        );
        let (scope, reason) = resolution.unresolved()[0];
        assert_eq!(scope, Some(BindingScope::Workspace));
        assert!(reason.contains("/gone/lilypond"), "{reason}");
    }

    #[test]
    fn an_incompatible_binding_is_reported_as_incompatible_not_as_missing() {
        let registry = registry(&[
            ("/old/lilypond", version(2, 24)),
            ("/new/lilypond", version(2, 26)),
        ]);
        let resolution = resolve(
            &registry,
            &[ScopedBinding::new(BindingScope::Workspace, "/old/lilypond")],
            &VersionRequirement::AtLeast(version(2, 26)),
        );

        let step = resolution
            .steps
            .iter()
            .find(|step| step.scope == Some(BindingScope::Workspace))
            .unwrap();
        let StepOutcome::Incompatible { compatibility } = &step.outcome else {
            panic!("expected an incompatible step, got {:?}", step.outcome)
        };
        assert!(matches!(
            compatibility.version,
            VersionVerdict::Older { .. }
        ));
        // The fall-through still finds one, and says it is a fallback.
        assert!(resolution.is_fallback());
        assert!(!resolution.has_unresolved_binding());
    }

    #[test]
    fn every_layer_appears_in_the_explanation_including_the_silent_ones() {
        let registry = registry(&[("/a/lilypond", version(2, 26))]);
        let resolution = resolve(&registry, &[], &VersionRequirement::Newest);
        // Five scopes plus the automatic-discovery line.
        assert_eq!(resolution.steps.len(), BindingScope::ALL.len() + 1);
        assert!(resolution
            .steps
            .iter()
            .filter(|step| step.scope.is_some())
            .all(|step| step.outcome == StepOutcome::NotConfigured));
    }

    #[test]
    fn nothing_anywhere_resolves_to_nothing_and_says_why() {
        let registry = registry(&[]);
        let resolution = resolve(&registry, &[], &VersionRequirement::Newest);
        assert!(resolution.selected.is_none());
        assert_eq!(resolution.origin, SelectionOrigin::None);
        assert!(resolution.has_unresolved_binding());
    }

    #[test]
    fn compatibility_distinguishes_older_newer_and_exact() {
        let toolchain = Toolchain::synthetic("/a/lilypond", version(2, 26), DiscoverySource::Path);
        let verdict = |requirement| Compatibility::of(&toolchain, &requirement).version;

        assert_eq!(
            verdict(VersionRequirement::Newest),
            VersionVerdict::Compatible
        );
        assert_eq!(
            verdict(VersionRequirement::Exact(version(2, 26))),
            VersionVerdict::Compatible
        );
        assert!(matches!(
            verdict(VersionRequirement::AtLeast(version(2, 24))),
            VersionVerdict::Newer { .. }
        ));
        assert!(matches!(
            verdict(VersionRequirement::AtLeast(version(2, 99))),
            VersionVerdict::Older { .. }
        ));
    }

    /// The capability shortfall is reported and is **not** what decides selection: a synthetic
    /// installation accepts one `-d` option and lacks every required one, and still resolves.
    #[test]
    fn a_capability_shortfall_is_reported_without_changing_which_installation_is_used() {
        let toolchain = Toolchain::synthetic("/a/lilypond", version(2, 26), DiscoverySource::Path);
        let compatibility = Compatibility::of(&toolchain, &VersionRequirement::Newest);
        assert!(!compatibility.missing_capabilities.is_empty());
        assert!(compatibility.is_usable());
        assert!(!compatibility.is_complete());

        let registry = registry(&[("/a/lilypond", version(2, 26))]);
        let resolution = resolve(
            &registry,
            &[ScopedBinding::new(BindingScope::User, "/a/lilypond")],
            &VersionRequirement::Newest,
        );
        assert_eq!(
            resolution.origin,
            SelectionOrigin::Binding(BindingScope::User)
        );
    }
}
