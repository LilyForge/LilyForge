// SPDX-License-Identifier: MIT OR Apache-2.0

//! The Rust injector — adding the probe to a [`BuildRequest`] cleanly.
//!
//! [`instrumented_request`] never mutates the user's source file: it adds `-dinclude-settings`
//! pointing at a copy of the committed, version-appropriate probe written into the build's own
//! output directory, and points `LILYFORGE_MANIFEST_PATH` (the environment variable the probe
//! itself reads — see `xtask/src/command/gen_probe_core.scm`) at exactly the path
//! [`lilybuild::artifact::manifest_candidate_path`] already predicts for it, so `lilybuild`'s own
//! artifact confirmation finds it without either crate hand-maintaining a second copy of the name.

use std::collections::BTreeMap;

use lilybuild::cmdline::CommandLine;
use lilybuild::request::{BuildRequest, DOptionValue};
use lilytool::LilyPondVersion;

/// The two probe files committed under `crates/groblens/probe/`, embedded at compile time — see
/// `crates/groblens/probe/PROVENANCE.md` for which installation generated each and when. Embedding
/// (rather than resolving a path relative to the crate's own source tree at runtime) is what lets a
/// distributed binary — `apps/lilyforge-cli`, in particular — instrument a build without the
/// repository checkout being present, exactly the reasoning `lilyparse::builtins`'s
/// `include_bytes!`-embedded `BuiltinDb` already established for the same shape of problem.
const PROBE_2_24: &str = include_str!("../probe/lilyforge-2.24.ly");
const PROBE_2_26: &str = include_str!("../probe/lilyforge-2.26.ly");

/// The environment variable the probe reads to learn where to write its manifest. Must match
/// `xtask/src/command/gen_probe_core.scm`'s own `(getenv "LILYFORGE_MANIFEST_PATH")` exactly.
pub const MANIFEST_PATH_ENV_VAR: &str = "LILYFORGE_MANIFEST_PATH";

/// The filename the probe is written to inside a build's own output directory, never alongside
/// the user's source. Chosen to be obviously LilyForge's own and unlikely to collide with
/// anything a user's project already writes there.
const INJECTED_PROBE_FILE_NAME: &str = "_lilyforge_probe.ly";

/// Maps a [`LilyPondVersion`]'s `(major, minor)` to the committed probe source appropriate for it.
///
/// Deliberately keyed by `(major, minor)`, not the full `(major, minor, patch)` triple — the
/// committed files are themselves named `lilyforge-<major>.<minor>.ly`
/// (`crates/groblens/probe/`), matching the version-coupling ADR-0006 names as a permanent
/// maintenance obligation at the minor-version granularity LilyPond's own internal Scheme API
/// actually changes at, not the patch level.
#[derive(Debug, Clone)]
pub struct ProbeRegistry {
    probes: BTreeMap<(u16, u16), &'static str>,
}

impl ProbeRegistry {
    /// The registry of probes committed to this build of `groblens` — currently 2.24 and 2.26, the
    /// supported LilyPond releases. Extending support for a new LilyPond minor version means
    /// running `cargo xtask gen-probe` against it and adding the resulting file's `include_str!`
    /// line above; nothing else in this type changes.
    #[must_use]
    pub fn committed() -> Self {
        let mut probes = BTreeMap::new();
        probes.insert((2, 24), PROBE_2_24);
        probes.insert((2, 26), PROBE_2_26);
        Self { probes }
    }

    /// An empty registry, for tests that construct their own probe sources rather than relying on
    /// the two committed ones.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            probes: BTreeMap::new(),
        }
    }

    /// Register (or replace) the probe source for one `(major, minor)` version.
    #[must_use]
    pub fn with_probe(mut self, major: u16, minor: u16, source: &'static str) -> Self {
        self.probes.insert((major, minor), source);
        self
    }

    /// The committed probe source for `version`'s `(major, minor)`, if one is registered.
    #[must_use]
    pub fn probe_source(&self, version: LilyPondVersion) -> Option<&'static str> {
        self.probes.get(&(version.major, version.minor)).copied()
    }
}

impl Default for ProbeRegistry {
    fn default() -> Self {
        Self::committed()
    }
}

/// Why a [`BuildRequest`] could not be instrumented.
#[derive(Debug, thiserror::Error)]
pub enum ProbeError {
    /// `registry` has no committed probe for `base`'s toolchain's `(major, minor)` version — a
    /// clear, typed refusal rather than a silent build that produces no manifest and no explanation
    /// why.
    #[error("no committed probe for LilyPond {0}")]
    NoProbeForVersion(LilyPondVersion),
    /// Writing the probe copy into the build's output directory failed (a read-only or missing
    /// directory, most likely). Distinct from [`ProbeError::NoProbeForVersion`] because this is
    /// an environment problem, not a version-support gap.
    #[error("could not write the probe file to {path}: {detail}")]
    Io {
        /// Where the write was attempted.
        path: String,
        /// The underlying I/O error, as text (kept as `String` rather than `std::io::Error` so
        /// this type stays trivially comparable like every other error type in this crate's
        /// dependency graph).
        detail: String,
    },
}

/// Add probe injection to `base`, returning a new [`BuildRequest`] whose profile asks LilyPond to
/// load the version-appropriate committed probe via `-dinclude-settings`.
///
/// The user's own source file (and every file in `base.unit`) is never touched: the probe is
/// written to a LilyForge-owned file inside `base.output_dir`, and only `base.profile` changes.
///
/// # Errors
///
/// [`ProbeError::NoProbeForVersion`] if `registry` has nothing for `base.toolchain`'s version;
/// [`ProbeError::Io`] if the probe copy could not be written. Neither error means the *build*
/// cannot proceed uninstrumented — a caller that receives one may fall back to `base` itself, per
/// this crate's survivability contract.
pub fn instrumented_request(
    base: BuildRequest,
    registry: &ProbeRegistry,
) -> Result<BuildRequest, ProbeError> {
    let version = base.toolchain.version();
    let source = registry
        .probe_source(version)
        .ok_or(ProbeError::NoProbeForVersion(version))?;

    std::fs::create_dir_all(base.output_dir.as_std_path()).map_err(|error| ProbeError::Io {
        path: base.output_dir.to_string(),
        detail: error.to_string(),
    })?;
    let probe_path = base
        .output_dir
        .join(INJECTED_PROBE_FILE_NAME)
        .map_err(|error| ProbeError::Io {
            path: base.output_dir.to_string(),
            detail: error.to_string(),
        })?;
    std::fs::write(probe_path.as_std_path(), source).map_err(|error| ProbeError::Io {
        path: probe_path.to_string(),
        detail: error.to_string(),
    })?;

    let profile = base.profile.clone().with_option(
        "include-settings",
        DOptionValue::String(probe_path.as_str().to_owned()),
    );

    Ok(BuildRequest { profile, ..base })
}

/// The environment [`instrumented_request`]'s caller must set on the spawned `lilypond` process so
/// the probe knows where to write its manifest — `(`[`MANIFEST_PATH_ENV_VAR`]`, path)`, where
/// `path` matches [`lilybuild::artifact::manifest_candidate_path`] exactly.
///
/// A separate function rather than something [`instrumented_request`] sets on the request itself:
/// `BuildRequest` carries no general environment map ([`CommandLine::environment`] is derived
/// fresh by `lilybuild::cmdline::build`, per that module's own "the one gate" design), so the
/// caller — whoever turns this request into a real [`CommandLine`] and spawns it — is the one
/// with somewhere to put it.
///
/// # Errors
///
/// `None` if `req` names no entry path to derive `{stem}.manifest` from — the same condition
/// `lilybuild::cmdline::CommandLine::build` itself already refuses to build a command line
/// without.
#[must_use]
pub fn manifest_environment(req: &BuildRequest) -> Option<(&'static str, String)> {
    let path = lilybuild::artifact::manifest_candidate_path(req)?;
    Some((MANIFEST_PATH_ENV_VAR, path.as_str().to_owned()))
}

/// Whether `cmdline` (already built via [`CommandLine::build`]) is instrumented — carries
/// `-dinclude-settings` pointing at a file this crate wrote. Used by tests and by callers that
/// want to confirm injection actually took effect before trusting a manifest's absence as "the
/// probe was never asked to run" rather than "the probe ran and failed."
#[must_use]
pub fn is_instrumented(cmdline: &CommandLine) -> bool {
    cmdline
        .argv()
        .iter()
        .any(|arg| arg.starts_with("-dinclude-settings=") && arg.contains(INJECTED_PROBE_FILE_NAME))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;

    use lilybuild::request::BuildProfile;
    use lilycore::vfs::VfsPath;
    use lilyproject::include::CompilationUnit;
    use lilyproject::model::ProjectFileId;
    use lilytool::{Capabilities, DiscoverySource, Toolchain};

    use super::*;

    fn toolchain(version: LilyPondVersion) -> Toolchain {
        Toolchain::from_parts(
            VfsPath::new("/opt/lily/bin/lilypond").unwrap(),
            version,
            VfsPath::new("/opt/lily/share/lilypond").unwrap(),
            Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  include-settings ('())  x\n",
            )
            .unwrap(),
            DiscoverySource::Path,
        )
    }

    fn request(dir: &std::path::Path, version: LilyPondVersion) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let entry_path =
            VfsPath::new(camino::Utf8Path::from_path(&dir.join("score.ly")).unwrap()).unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(entry, entry_path);
        let output_dir = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();
        BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            profile: BuildProfile::default_svg(),
            toolchain: toolchain(version),
            working_dir: output_dir.clone(),
            output_dir,
            include_paths: Vec::new(),
            timeout: None,
            approval: lilybuild::trust::Approval::for_level(lilybuild::trust::TrustLevel::Trusted),
        }
    }

    #[test]
    fn a_registered_version_is_instrumented_without_touching_the_user_s_files() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path(), LilyPondVersion::new(2, 26, 0));
        let registry = ProbeRegistry::empty().with_probe(2, 26, "; test probe\n");

        let original_entry = req.unit.entry;
        let original_files = req.unit.files.clone();
        let instrumented = instrumented_request(req, &registry).unwrap();

        assert_eq!(instrumented.unit.entry, original_entry);
        assert_eq!(instrumented.unit.files, original_files);
        assert_eq!(instrumented.profile.name(), "default");
        let probe_file = dir.path().join("_lilyforge_probe.ly");
        assert_eq!(
            std::fs::read_to_string(&probe_file).unwrap(),
            "; test probe\n"
        );
    }

    #[test]
    fn an_unregistered_version_is_a_typed_refusal_not_a_silent_no_op() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path(), LilyPondVersion::new(2, 99, 0));
        let registry = ProbeRegistry::empty().with_probe(2, 26, "; test probe\n");

        let error = instrumented_request(req, &registry).unwrap_err();
        assert!(matches!(error, ProbeError::NoProbeForVersion(v) if v.minor == 99));
    }

    #[test]
    fn the_committed_registry_covers_both_2_24_and_2_26() {
        let registry = ProbeRegistry::committed();
        assert!(registry
            .probe_source(LilyPondVersion::new(2, 24, 4))
            .is_some());
        assert!(registry
            .probe_source(LilyPondVersion::new(2, 26, 0))
            .is_some());
        assert!(registry
            .probe_source(LilyPondVersion::new(2, 25, 0))
            .is_none());
    }

    #[test]
    fn manifest_environment_matches_lilybuild_s_own_prediction() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path(), LilyPondVersion::new(2, 26, 0));
        let (var, path) = manifest_environment(&req).unwrap();
        assert_eq!(var, MANIFEST_PATH_ENV_VAR);
        let predicted = lilybuild::artifact::manifest_candidate_path(&req).unwrap();
        assert_eq!(path, predicted.as_str());
    }

    #[test]
    fn instrumented_request_leaves_a_build_line_lilybuild_recognises_as_instrumented() {
        let dir = tempfile::tempdir().unwrap();
        let req = request(dir.path(), LilyPondVersion::new(2, 26, 0));
        let registry = ProbeRegistry::empty().with_probe(2, 26, "; test probe\n");
        let caps = Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  include-settings ('())  x\n  \
             point-and-click (#t)  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and \
             'svg.\n",
        )
        .unwrap();

        let instrumented = instrumented_request(req, &registry).unwrap();
        let cmdline = CommandLine::build(&instrumented, &caps).unwrap();
        assert!(is_instrumented(&cmdline));
    }
}
