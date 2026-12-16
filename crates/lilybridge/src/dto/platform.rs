// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `platform` domain: what this build can ask the operating system to do, and the one safe way
//! to name a file to it.
//!
//! # The rule this domain exists to enforce
//!
//! **The frontend never names an absolute path to a native action.** Reveal-in-file-manager,
//! open-with-default-application and export-to-a-chosen-destination are new native capability on
//! three operating systems; the audit was explicit that granting them is a decision with packaging
//! and qualification consequences, not a configuration detail. So the grant is made as narrow as
//! the action allows: a client names a [`PlatformTargetDto`] — an artifact handle, a
//! project-relative path, or the project's output directory — and the backend resolves it against
//! state it already owns. A path outside the open project and the artifact store is refused before
//! any operating-system call happens.
//!
//! # Honest degradation
//!
//! [`PlatformCapabilitiesDto`] is what a client asks before offering an action. An action whose
//! grant is absent in this build is reported as unavailable and the control is dropped or
//! disabled — never shown and then silently doing nothing.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a native action is being asked to act on.
///
/// Deliberately not a path. See this module's own documentation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case", tag = "kind")]
pub enum PlatformTargetDto {
    /// A build artifact, by the opaque handle
    /// [`crate::dto::build::ArtifactHandleDto::id`] carries.
    Artifact {
        /// The handle.
        id: String,
    },
    /// A file inside the open project, by its project-relative path.
    ProjectFile {
        /// Relative to the project root. A path that escapes the root is refused.
        path: String,
    },
    /// The open project's output directory.
    OutputDir,
    /// The open project's root.
    ProjectRoot,
}

/// Which native actions this build can perform.
///
/// Every field is a statement about the **shipped capability set**, not about whether an action
/// would succeed for a particular file: a capability that is granted still reports a per-call
/// failure normally.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
#[allow(
    clippy::struct_excessive_bools,
    reason = "four independent capability grants, each named after the action it permits. \
              Collapsing them into a bitflag or a set would make the wire form less legible and \
              the generated TypeScript worse, for a type whose entire purpose is to be read \
              field by field before offering a control."
)]
pub struct PlatformCapabilitiesDto {
    /// Show a file in Finder, Explorer or the desktop file manager.
    pub reveal: bool,
    /// Hand a file to the operating system's default application for its type.
    pub open_external: bool,
    /// Copy a resolved artifact to a destination the user chose.
    pub export: bool,
    /// Print. **Always the documented external route**: no desktop platform exposes printing
    /// headlessly, so this is open-with-default-application plus the application's own print
    /// command, and saying so is more honest than a button that appears to print directly.
    pub print: bool,
}

/// `platform/resolve`'s response: an absolute path the *backend* produced, for the one call that
/// is about to use it.
///
/// Returned to the application's own Tauri command layer, never rendered: it exists so that the
/// native side has a validated path without the webview having supplied one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ResolvedPathDto {
    /// The absolute path.
    pub path: String,
    /// Whether it exists right now. A recorded artifact that has been cleaned resolves to a path
    /// that is not there, and saying so lets the caller report "no longer available; rebuild to
    /// view it" rather than handing the operating system a missing file.
    pub exists: bool,
    /// Whether it is a directory, so a caller can choose between revealing a file and opening a
    /// folder.
    pub is_directory: bool,
}

/// Parameters for `platform/resolve` and `platform/export`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct PlatformTargetParamsDto {
    /// What to act on.
    pub target: PlatformTargetDto,
    /// For `platform/export`: the absolute destination the user chose in the native save dialog.
    ///
    /// The one absolute path a client does supply, and the only one it can: it names a file the
    /// user themselves picked a moment ago, in a dialog the operating system drew. Copying *to* it
    /// mutates nothing LilyForge owns — in particular it never touches the build cache.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub destination: Option<String>,
}

/// `platform/export`'s response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ExportResultDto {
    /// Where it was written.
    pub destination: String,
    /// How many bytes were copied.
    pub bytes: u64,
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn a_target_round_trips_through_json_with_a_tagged_kind() {
        let target = PlatformTargetDto::Artifact {
            id: "abc123".to_owned(),
        };
        let json = serde_json::to_value(&target).unwrap();
        assert_eq!(json["kind"], "artifact");
        assert_eq!(
            serde_json::from_value::<PlatformTargetDto>(json).unwrap(),
            target
        );
    }

    #[test]
    fn capabilities_default_to_nothing_granted() {
        let capabilities = PlatformCapabilitiesDto::default();
        assert!(!capabilities.reveal);
        assert!(!capabilities.open_external);
        assert!(!capabilities.export);
        assert!(!capabilities.print);
    }
}
