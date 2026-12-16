// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `target` domain: **what am I building, and what am I looking at?**
//!
//! A projection of [`lilyproject::target`], which owns the model. Nothing here decides anything:
//! whether a target is available, which profiles a project offers and which target is the default
//! are all computed in `lilyproject` against the resolved project, precisely so that the frontend
//! cannot answer them from a hard-coded list.

use lilyproject::target::{BuildTarget, TargetUnavailable};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where an entry point came from. Mirrors [`lilyproject::model::EntryPointOrigin`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EntryPointOriginDto {
    /// The manifest's `[[entry]]` table names it.
    Declared,
    /// Entry-point inference selected it.
    Inferred,
}

impl From<lilyproject::model::EntryPointOrigin> for EntryPointOriginDto {
    fn from(origin: lilyproject::model::EntryPointOrigin) -> Self {
        match origin {
            lilyproject::model::EntryPointOrigin::Declared => Self::Declared,
            lilyproject::model::EntryPointOrigin::Inferred => Self::Inferred,
        }
    }
}

/// Why a target cannot be built. Mirrors [`TargetUnavailable`].
///
/// Carries the rendered sentence as well as the structured cause: a client shows the sentence, and
/// a test or a headless caller matches on the cause. The software *explains* an unavailable target
/// rather than omitting it — an omitted target looks like a bug in the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TargetUnavailableDto {
    /// A stable cause name: `missing-entry`, `unknown-profile`, `unresolved-includes`.
    pub cause: String,
    /// The reason in words, from the domain type's own `Display`.
    pub message: String,
}

impl From<&TargetUnavailable> for TargetUnavailableDto {
    fn from(unavailable: &TargetUnavailable) -> Self {
        Self {
            cause: match unavailable {
                TargetUnavailable::MissingEntry { .. } => "missing-entry",
                TargetUnavailable::UnknownProfile { .. } => "unknown-profile",
                TargetUnavailable::UnresolvedIncludes { .. } => "unresolved-includes",
            }
            .to_owned(),
            message: unavailable.to_string(),
        }
    }
}

/// One thing a user can build. Mirrors [`BuildTarget`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildTargetDto {
    /// The stable identity, as a [`lilyproject::target::BuildTargetId::key`]. What every
    /// target-scoped surface persists and correlates on.
    pub id: String,
    /// The entry point, relative to the project root.
    pub entry: String,
    /// The profile.
    pub profile: String,
    /// The entry point's declared name — *Violin part*, not `parts/violin.ly`. It is what reaches
    /// the screen.
    pub name: String,
    /// Whether the manifest declared this entry point or inference found it. Shown beside the
    /// name, because "LilyForge guessed this" and "the project says this" are different claims.
    pub origin: EntryPointOriginDto,
    /// What kind of output it produces, when the manifest declares one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub role: Option<String>,
    /// Whether this is the project's default target.
    pub is_default: bool,
    /// Whether it can be built as it stands.
    pub available: bool,
    /// Why not, when it cannot. Empty when it can.
    pub unavailable: Vec<TargetUnavailableDto>,
}

impl From<&BuildTarget> for BuildTargetDto {
    fn from(target: &BuildTarget) -> Self {
        Self {
            id: target.id.key(),
            entry: target.id.entry().to_string(),
            profile: target.id.profile().to_owned(),
            name: target.name.clone(),
            origin: EntryPointOriginDto::from(target.origin),
            role: target.role.as_ref().map(ToString::to_string),
            is_default: target.is_default,
            available: target.is_available(),
            unavailable: target
                .unavailable
                .iter()
                .map(TargetUnavailableDto::from)
                .collect(),
        }
    }
}

/// `target/list`'s response: every target this project offers, the profiles it can be built under,
/// and which target is the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TargetListDto {
    /// One target per entry point, under the project's default profile, in entry-point order.
    pub targets: Vec<BuildTargetDto>,
    /// Every profile this project offers: the built-in ones plus every `[build.profiles.<name>]`
    /// the manifest declares.
    pub profiles: Vec<String>,
    /// The profile preselected when nothing else says — the manifest's `default-profile`.
    pub default_profile: String,
    /// The default target's id, when the project has one. A project with no entry point at all —
    /// a library of `.ily` files — has none, which is a normal state and not an error.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub default_target: Option<String>,
    /// The project root these targets belong to, so a client can tell a stale list from a current
    /// one after a project switch.
    pub root: String,
}

/// Parameters for `target/resolve`: one target id, or one (entry, profile) pair.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ResolveTargetParamsDto {
    /// A [`lilyproject::target::BuildTargetId::key`].
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub id: Option<String>,
    /// The entry point, relative to the project root. Used with `profile` when `id` is absent.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub entry: Option<String>,
    /// The profile. Used with `entry` when `id` is absent; the project's default otherwise.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<String>,
}

/// `target/resolve`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ResolveTargetResultDto {
    /// The target, or absent when the id names nothing in this project — which is what a session
    /// restoring a target whose entry point has since been deleted gets, and the cue to fall back
    /// to the default.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub target: Option<BuildTargetDto>,
}

/// Parameters for `target/build-many`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildTargetsParamsDto {
    /// The targets to build, by id. Empty means **every** available target — what a
    /// *Build All Targets* command sends.
    #[serde(default)]
    pub ids: Vec<String>,
    /// Confirm building this project even though it is not marked trusted, exactly as
    /// [`crate::dto::build::BuildRunParamsDto::trust`] does. Asked once for the whole set, not
    /// once per target: the trust decision is about the project.
    #[serde(default)]
    pub trust: bool,
    /// Build this once with this LilyPond, whatever any persistent scope says.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub toolchain: Option<String>,
}

/// `target/build-many`'s response: what was accepted, and what was refused and why.
///
/// A partial success is the ordinary case — a project with four parts and one broken include
/// builds three targets and explains the fourth — so this is never an all-or-nothing error.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct BuildTargetsResultDto {
    /// One entry per target that entered the queue.
    pub accepted: Vec<AcceptedTargetDto>,
    /// One entry per target that did not, with the reason.
    pub refused: Vec<RefusedTargetDto>,
}

/// One target that entered the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct AcceptedTargetDto {
    /// The target id.
    pub target_id: String,
    /// The queue entry id, for `build/cancel` and the progress/log topics.
    pub id: String,
}

/// One target that did not enter the queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RefusedTargetDto {
    /// The target id.
    pub target_id: String,
    /// Why.
    pub reason: String,
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn an_unavailable_reason_carries_both_a_cause_and_a_sentence() {
        let dto = TargetUnavailableDto::from(&TargetUnavailable::UnknownProfile {
            profile: "nonsense".to_owned(),
            available: vec!["default".to_owned(), "draft".to_owned()],
        });
        assert_eq!(dto.cause, "unknown-profile");
        assert!(dto.message.contains("nonsense"), "{}", dto.message);
        assert!(dto.message.contains("draft"), "{}", dto.message);
    }

    #[test]
    fn an_unresolved_include_reports_its_own_cause() {
        let dto = TargetUnavailableDto::from(&TargetUnavailable::UnresolvedIncludes { count: 2 });
        assert_eq!(dto.cause, "unresolved-includes");
        assert!(dto.message.contains('2'), "{}", dto.message);
    }

    #[test]
    fn an_empty_list_is_a_valid_answer_rather_than_an_absent_one() {
        let list = TargetListDto::default();
        assert!(list.targets.is_empty());
        assert!(list.default_target.is_none());
    }
}
