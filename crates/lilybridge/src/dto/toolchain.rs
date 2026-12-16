// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `toolchain` domain: everything the LilyPond Toolchain Manager shows and does.
//!
//! # Why a domain of its own, beside `build`
//!
//! `build` already carries [`ToolchainDto`] — the projection of one identified installation —
//! because a build has to name the LilyPond it used. This domain is everything *around* that one
//! value: the candidates discovery refused, the bindings that were expressed and where, the
//! registrations a user made, and the chain of reasoning that ends in one installation being
//! chosen. That is a management surface, not a build fact, so it is its own domain root rather than
//! four more fields on a build DTO.
//!
//! # Every type here is a projection
//!
//! Nothing in this module decides anything. [`ToolchainResolutionDto`] is [`lilytool::resolve()`]'s
//! answer rendered for the wire; [`ToolchainInventoryDto`] is the registry plus the user's
//! registrations; the advice string is [`lilytool::Platform::installation_advice`]'s own words, not
//! a second IDE-only copy of it.

use lilytool::discovery::{RejectedCandidate, UnresolvedBinding};
use lilytool::registration::ToolchainRegistration;
use lilytool::resolve::{
    BindingScope, Compatibility, ResolutionStep, SelectionOrigin, StepOutcome, ToolchainResolution,
    VersionVerdict,
};
use lilytool::{BinaryFingerprint, Toolchain};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::build::{DiscoverySourceDto, ToolchainDto};

/// A candidate that was executed and refused. Mirrors [`RejectedCandidate`].
///
/// `docs/CLI.md` §4.2 calls this "the field that answers *why isn't my LilyPond detected?*": the
/// IDE shows the same refusal the CLI prints for the same machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RejectedCandidateDto {
    /// Where it is.
    pub path: String,
    /// Which precedence layer produced it.
    pub source: DiscoverySourceDto,
    /// `lilytool`'s own reason string, verbatim.
    pub reason: String,
}

impl From<&RejectedCandidate> for RejectedCandidateDto {
    fn from(rejected: &RejectedCandidate) -> Self {
        Self {
            path: rejected.path.to_string(),
            source: DiscoverySourceDto::from(rejected.source),
            reason: rejected.reason.clone(),
        }
    }
}

/// A path a user named that resolved to no executable at all. Mirrors [`UnresolvedBinding`].
///
/// Distinct from [`RejectedCandidateDto`] because the two mean different things to a user: a
/// refused candidate is "this is not LilyPond", an unresolved binding is "the LilyPond you asked
/// for is not there". The second must never be silently reported as neither.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct UnresolvedBindingDto {
    /// Exactly what the user wrote — not necessarily a valid path, which is the point.
    pub value: String,
    /// Which layer expressed it.
    pub source: DiscoverySourceDto,
    /// Why it resolved to nothing.
    pub reason: String,
}

impl From<&UnresolvedBinding> for UnresolvedBindingDto {
    fn from(unresolved: &UnresolvedBinding) -> Self {
        Self {
            value: unresolved.value.clone(),
            source: DiscoverySourceDto::from(unresolved.source),
            reason: unresolved.reason.clone(),
        }
    }
}

/// What a binary looked like when it was last probed. Mirrors [`BinaryFingerprint`].
///
/// This is what makes "last validated" mean something. A binary that has been replaced on disk has
/// a different size or modification time, so the fingerprint no longer matches and the probe is
/// visibly stale rather than quietly wrong.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BinaryFingerprintDto {
    /// The path that was fingerprinted.
    pub path: String,
    /// Its size in bytes.
    pub size_bytes: u64,
    /// Its modification time in nanoseconds since the Unix epoch, where the platform reports one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub modified_unix_ns: Option<u64>,
}

impl From<&BinaryFingerprint> for BinaryFingerprintDto {
    fn from(fingerprint: &BinaryFingerprint) -> Self {
        Self {
            path: fingerprint.path().to_owned(),
            size_bytes: fingerprint.size_bytes(),
            modified_unix_ns: fingerprint.modified_unix_ns(),
        }
    }
}

/// How an installation's version stands against a project's requirement. Mirrors
/// [`VersionVerdict`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", tag = "verdict")]
pub enum VersionVerdictDto {
    /// Satisfies it exactly.
    Compatible,
    /// Satisfies it and is newer.
    Newer {
        /// What the project asked for.
        required: String,
    },
    /// Older than the requirement.
    Older {
        /// What the project asked for.
        required: String,
        /// What this installation is.
        found: String,
    },
}

impl From<&VersionVerdict> for VersionVerdictDto {
    fn from(verdict: &VersionVerdict) -> Self {
        match verdict {
            VersionVerdict::Compatible => Self::Compatible,
            VersionVerdict::Newer { required } => Self::Newer {
                required: required.clone(),
            },
            VersionVerdict::Older { required, found } => Self::Older {
                required: required.clone(),
                found: found.clone(),
            },
        }
    }
}

/// Version verdict and capability shortfall, kept apart. Mirrors [`Compatibility`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CompatibilityDto {
    /// The version comparison.
    pub version: VersionVerdictDto,
    /// `-d` options LilyForge depends on that this installation does not accept.
    pub missing_capabilities: Vec<String>,
    /// Whether a build could use it at all — the version satisfies the requirement.
    pub usable: bool,
    /// Whether everything is in order: usable *and* nothing missing.
    pub complete: bool,
}

impl From<&Compatibility> for CompatibilityDto {
    fn from(compatibility: &Compatibility) -> Self {
        Self {
            version: VersionVerdictDto::from(&compatibility.version),
            missing_capabilities: compatibility.missing_capabilities.clone(),
            usable: compatibility.is_usable(),
            complete: compatibility.is_complete(),
        }
    }
}

/// One installation as the Toolchain Manager lists it: the identity, plus everything about it that
/// depends on this machine and this project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainEntryDto {
    /// The installation itself.
    pub toolchain: ToolchainDto,
    /// The user's own name for it, if they registered it and gave one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub label: Option<String>,
    /// Whether the user registered this one by hand, as opposed to discovery finding it.
    pub registered: bool,
    /// Exactly what the user typed when registering, when that differs from the canonical path — a
    /// symlink or an installation prefix.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub registered_as: Option<String>,
    /// Whether this is the one automatic discovery would choose with no binding anywhere.
    pub is_discovery_default: bool,
    /// How it stands against the open project's requirement. `None` when no project is open, since
    /// compatibility is a statement about a project and there is nothing to compare against.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub compatibility: Option<CompatibilityDto>,
    /// The scopes currently binding to this installation, if any.
    pub bound_at: Vec<BindingScopeDto>,
}

/// The Toolchain Manager's whole inventory: what is here, what was refused, and what was asked for
/// and is not here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainInventoryDto {
    /// Every usable installation.
    pub toolchains: Vec<ToolchainEntryDto>,
    /// Candidates that were executed and refused.
    pub rejected: Vec<RejectedCandidateDto>,
    /// Paths a user named that resolved to nothing.
    pub unresolved: Vec<UnresolvedBindingDto>,
    /// The platform this machine is, as `lilytool` names it.
    pub platform: String,
    /// How to install LilyPond here — [`lilytool::Platform::installation_advice`]'s own words, so
    /// the IDE and `lilyforge toolchain check` say the same thing.
    pub installation_advice: String,
    /// The escape hatches the CLI already documents, routed rather than restated.
    pub override_variable: String,
    /// What the open project asks for, when one is open.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub requirement: Option<String>,
    /// The oldest LilyPond LilyForge supports, for a message that has to name it.
    pub minimum_supported_version: String,
}

/// Where a binding was expressed. Mirrors [`BindingScope`].
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "kebab-case")]
pub enum BindingScopeDto {
    /// One build only.
    Session,
    /// One build target within the open project.
    Target,
    /// The open project's own configuration.
    Workspace,
    /// The user's default.
    User,
}

impl From<BindingScope> for BindingScopeDto {
    fn from(scope: BindingScope) -> Self {
        match scope {
            BindingScope::Session => Self::Session,
            BindingScope::Target => Self::Target,
            BindingScope::Workspace => Self::Workspace,
            BindingScope::User => Self::User,
        }
    }
}

impl From<BindingScopeDto> for BindingScope {
    fn from(scope: BindingScopeDto) -> Self {
        match scope {
            BindingScopeDto::Session => Self::Session,
            BindingScopeDto::Target => Self::Target,
            BindingScopeDto::Workspace => Self::Workspace,
            BindingScopeDto::User => Self::User,
        }
    }
}

/// What one precedence layer contributed. Mirrors [`StepOutcome`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", tag = "outcome")]
pub enum StepOutcomeDto {
    /// Nobody configured this layer.
    NotConfigured,
    /// It named a path that is not a usable installation.
    Unresolved {
        /// Why.
        reason: String,
    },
    /// It named a usable installation that cannot build this project.
    Incompatible {
        /// How it fails.
        compatibility: CompatibilityDto,
    },
    /// Its installation was chosen.
    Selected,
    /// A higher-precedence layer had already decided.
    NotReached,
}

impl From<&StepOutcome> for StepOutcomeDto {
    fn from(outcome: &StepOutcome) -> Self {
        match outcome {
            StepOutcome::NotConfigured => Self::NotConfigured,
            StepOutcome::Unresolved { reason } => Self::Unresolved {
                reason: reason.clone(),
            },
            StepOutcome::Incompatible { compatibility } => Self::Incompatible {
                compatibility: CompatibilityDto::from(compatibility),
            },
            StepOutcome::Selected => Self::Selected,
            StepOutcome::NotReached => Self::NotReached,
        }
    }
}

/// One line of the **Why this LilyPond?** explanation. Mirrors [`ResolutionStep`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ResolutionStepDto {
    /// The scope, or absent for the automatic-discovery fallback.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub scope: Option<BindingScopeDto>,
    /// A phrase naming the layer, for a report a person reads.
    pub describes: String,
    /// The path this layer named, when it named one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub binary: Option<String>,
    /// What happened.
    pub outcome: StepOutcomeDto,
}

impl From<&ResolutionStep> for ResolutionStepDto {
    fn from(step: &ResolutionStep) -> Self {
        Self {
            scope: step.scope.map(BindingScopeDto::from),
            describes: step.scope.map_or_else(
                || "automatic discovery".to_owned(),
                |scope| scope.describe().to_owned(),
            ),
            binary: step.binary.clone(),
            outcome: StepOutcomeDto::from(&step.outcome),
        }
    }
}

/// Why the selected installation was selected. Mirrors [`SelectionOrigin`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", tag = "origin")]
pub enum SelectionOriginDto {
    /// A binding at this scope named it.
    Binding {
        /// Which scope.
        scope: BindingScopeDto,
    },
    /// Nobody bound anything; automatic discovery chose it.
    AutomaticFallback,
    /// Nothing was selected.
    None,
}

impl From<&SelectionOrigin> for SelectionOriginDto {
    fn from(origin: &SelectionOrigin) -> Self {
        match origin {
            SelectionOrigin::Binding(scope) => Self::Binding {
                scope: BindingScopeDto::from(*scope),
            },
            SelectionOrigin::AutomaticFallback => Self::AutomaticFallback,
            SelectionOrigin::None => Self::None,
        }
    }
}

/// The **Why this LilyPond?** answer in full. Mirrors [`ToolchainResolution`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainResolutionDto {
    /// The installation a build would use, if there is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub selected: Option<ToolchainDto>,
    /// Why.
    pub origin: SelectionOriginDto,
    /// Whether the selection came from automatic discovery rather than from anything anybody said.
    /// A fallback is always visibly a fallback.
    pub is_fallback: bool,
    /// Whether some layer named a path that could not be resolved — true even when a lower layer
    /// then supplied a usable installation, because that is exactly the state a user must be told
    /// about.
    pub has_unresolved_binding: bool,
    /// Every layer, in descending precedence, including the ones that said nothing.
    pub steps: Vec<ResolutionStepDto>,
    /// What was resolved against.
    pub requirement: String,
    /// The target this resolution is for, when it is for one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target: Option<String>,
}

impl ToolchainResolutionDto {
    /// Project a [`ToolchainResolution`].
    #[must_use]
    pub fn project(resolution: &ToolchainResolution, target: Option<String>) -> Self {
        Self {
            selected: resolution.selected.as_ref().map(ToolchainDto::from),
            origin: SelectionOriginDto::from(&resolution.origin),
            is_fallback: resolution.is_fallback(),
            has_unresolved_binding: resolution.has_unresolved_binding(),
            steps: resolution
                .steps
                .iter()
                .map(ResolutionStepDto::from)
                .collect(),
            requirement: resolution.requirement.to_string(),
            target,
        }
    }
}

/// Parameters for `toolchain/register`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RegisterToolchainParamsDto {
    /// An application bundle, an installation prefix, a `bin` directory, or the executable itself
    /// — every form [`lilytool::discovery::DiscoveryOptions::explicit`] accepts.
    pub path: String,
    /// A name for it, if the user gave one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub label: Option<String>,
}

/// Parameters for `toolchain/forget`, `toolchain/label` and `toolchain/validate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainBinaryParamsDto {
    /// The installation's executable path.
    pub binary: String,
    /// The new label, for `toolchain/label`. Absent clears it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub label: Option<String>,
}

/// Parameters for `toolchain/bind` and `toolchain/unbind`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BindToolchainParamsDto {
    /// Which scope to write. [`BindingScopeDto::Session`] is refused: a session override is passed
    /// to one build, never persisted, so binding it would be a write with nowhere to go.
    pub scope: BindingScopeDto,
    /// The installation to bind. Absent for `toolchain/unbind`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub binary: Option<String>,
    /// Which target, for [`BindingScopeDto::Target`]. A
    /// [`lilyproject::target::BuildTargetId::key`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target: Option<String>,
}

/// Parameters for `toolchain/resolve`: which target's resolution to explain.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ResolveToolchainParamsDto {
    /// The target, as a [`lilyproject::target::BuildTargetId::key`]. Absent resolves for the
    /// project as a whole, which is what the status bar shows.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target: Option<String>,
    /// A one-build override to include as the highest-precedence layer, so the Build Manager can
    /// show what *would* happen before committing to it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub session_override: Option<String>,
}

/// One manual registration, for a client that wants the list without re-deriving it from the
/// inventory. Mirrors [`ToolchainRegistration`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainRegistrationDto {
    /// The canonical executable path.
    pub binary: String,
    /// What the user typed.
    pub as_registered: String,
    /// Their name for it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub label: Option<String>,
    /// When it was registered.
    pub added_at_unix_ms: u64,
}

impl From<&ToolchainRegistration> for ToolchainRegistrationDto {
    fn from(registration: &ToolchainRegistration) -> Self {
        Self {
            binary: registration.binary.clone(),
            as_registered: registration.as_registered.clone(),
            label: registration.label.clone(),
            added_at_unix_ms: registration.added_at_unix_ms,
        }
    }
}

/// What a mutating `toolchain/*` call answers: the new inventory, so a client never has to guess
/// what changed and never renders a stale list after a registration.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ToolchainMutationResultDto {
    /// The inventory as it now stands.
    pub inventory: ToolchainInventoryDto,
    /// Every manual registration as it now stands.
    pub registrations: Vec<ToolchainRegistrationDto>,
    /// A one-line statement of what happened, for a notification — "already registered as …",
    /// "forgotten", "revalidated". Never an error: a failure is a [`crate::envelope::BridgeError`].
    pub summary: String,
}

/// Build the compatibility projection for `toolchain` against `requirement`, or `None` when there
/// is no project to compare against.
#[must_use]
pub fn compatibility_of(
    toolchain: &Toolchain,
    requirement: Option<&lilytool::VersionRequirement>,
) -> Option<CompatibilityDto> {
    requirement
        .map(|requirement| CompatibilityDto::from(&Compatibility::of(toolchain, requirement)))
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilytool::resolve::ScopedBinding;
    use lilytool::{ToolchainRegistry, VersionRequirement};

    use super::*;

    #[test]
    fn a_binding_scope_round_trips_through_its_dto() {
        for scope in BindingScope::ALL {
            assert_eq!(BindingScope::from(BindingScopeDto::from(scope)), scope);
        }
    }

    #[test]
    fn a_resolution_with_nothing_anywhere_projects_without_panicking() {
        let registry = ToolchainRegistry::new(lilycore::vfs::VfsPath::new("/tmp/c").unwrap());
        let resolution = lilytool::resolve::resolve(&registry, &[], &VersionRequirement::Newest);
        let dto = ToolchainResolutionDto::project(&resolution, None);

        assert!(dto.selected.is_none());
        assert_eq!(dto.origin, SelectionOriginDto::None);
        // Every layer is still explained, including the silent ones.
        assert_eq!(dto.steps.len(), BindingScope::ALL.len() + 1);
        assert!(dto
            .steps
            .iter()
            .any(|step| step.describes == "automatic discovery"));
    }

    /// At the wire, the unresolved binding survives projection, and so does the fact that it was
    /// not what got used.
    #[test]
    fn an_unresolved_binding_survives_projection() {
        let registry = ToolchainRegistry::new(lilycore::vfs::VfsPath::new("/tmp/c").unwrap());
        let resolution = lilytool::resolve::resolve(
            &registry,
            &[ScopedBinding::new(BindingScope::User, "/gone/lilypond")],
            &VersionRequirement::Newest,
        );
        let dto =
            ToolchainResolutionDto::project(&resolution, Some("score.ly::default".to_owned()));

        assert!(dto.has_unresolved_binding);
        assert_eq!(dto.target.as_deref(), Some("score.ly::default"));
        let user_step = dto
            .steps
            .iter()
            .find(|step| step.scope == Some(BindingScopeDto::User))
            .expect("the user layer is explained");
        assert!(matches!(
            user_step.outcome,
            StepOutcomeDto::Unresolved { .. }
        ));
        assert_eq!(user_step.binary.as_deref(), Some("/gone/lilypond"));
    }

    #[test]
    fn an_inventory_defaults_to_empty_rather_than_absent() {
        let inventory = ToolchainInventoryDto::default();
        assert!(inventory.toolchains.is_empty());
        assert!(inventory.rejected.is_empty());
        assert!(inventory.unresolved.is_empty());
    }
}
