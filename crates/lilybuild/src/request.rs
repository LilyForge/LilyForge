// SPDX-License-Identifier: MIT OR Apache-2.0

//! The build vocabulary's inputs: [`BuildRequest`] and [`BuildProfile`].
//!
//! # Why `BuildRequest::paths` exists
//!
//! `lilyproject::include::CompilationUnit` carries [`ProjectFileId`]s, not paths — by design, since
//! an id is scoped to one `Project`'s [`lilyproject::index::ProjectIndex`] and a `CompilationUnit`
//! is meant to travel without one. But a compiler driver has to turn every file in the unit into an
//! argument or a diagnostic's file identity, and `lilybuild` — which depends on `lilyproject` but
//! not on a live `Project` — cannot resolve an id back to a path on its own. `BuildRequest::paths`
//! is the resolved snapshot the caller (`apps/lilyforge-cli`, and later `lilyls`) is expected to
//! build once from `ProjectIndex::by_id` before constructing the request. It is stated here because
//! it is the one field a reader would not otherwise expect a build request to carry.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::time::Duration;

use lilycore::vfs::VfsPath;
use lilyproject::include::CompilationUnit;
use lilyproject::manifest::{ManifestValue, ProfileSpec};
use lilyproject::model::ProjectFileId;
use lilytool::{Backend, Capabilities, Toolchain};
use rustc_hash::FxHasher;

use crate::error::ValidationError;

/// One `-d` option's value, carried without interpretation until it is rendered into an argument.
///
/// Mirrors [`ManifestValue`]'s shape exactly: every variant here is constructible either by
/// converting a manifest value or by a caller such as [`BuildProfile::default_svg`] spelling one
/// directly, with no separate representation needed for the "not from a manifest" case.
#[derive(Debug, Clone, PartialEq)]
pub enum DOptionValue {
    /// A boolean: `-dname` when `true`, `-dno-name` when `false`.
    Bool(bool),
    /// A bare string, rendered as `-dname=value` with no quoting — argv is not a shell.
    String(String),
    /// An integer, rendered as `-dname=value`.
    Integer(i64),
    /// A float, rendered as `-dname=value`.
    Float(f64),
}

impl From<ManifestValue> for DOptionValue {
    fn from(value: ManifestValue) -> Self {
        match value {
            ManifestValue::String(value) => Self::String(value),
            ManifestValue::Integer(value) => Self::Integer(value),
            ManifestValue::Float(value) => Self::Float(value),
            ManifestValue::Boolean(value) => Self::Bool(value),
        }
    }
}

/// The value of LilyPond's own `--loglevel`, distinct from `lilycore::config::LogLevel`, which is
/// LilyForge's own logging and has no bearing on what LilyPond itself prints.
///
/// Verified empirically that the phase vocabulary progress reporting depends on (`Parsing...`,
/// `Interpreting music...`, and so on) is **not** printed at `PROGRESS` or `BASIC_PROGRESS` — only
/// a `Processing` line naming the file, and the final `Success:`/`fatal error:` line, are. It first
/// appears at `INFO`, which is why that is this crate's default rather than `PROGRESS`. Recorded in
/// `docs/BUILDS.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogLevel {
    /// `NONE`.
    None,
    /// `ERROR`.
    Error,
    /// `WARNING`.
    Warning,
    /// `BASIC_PROGRESS`.
    BasicProgress,
    /// `PROGRESS`.
    Progress,
    /// `INFO` — the default this crate requests when nothing else is said, because it is the lowest
    /// level that still prints the phase vocabulary progress reporting depends on.
    #[default]
    Info,
    /// `DEBUG`.
    Debug,
}

impl LogLevel {
    /// The spelling `--loglevel` accepts.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "NONE",
            Self::Error => "ERROR",
            Self::Warning => "WARNING",
            Self::BasicProgress => "BASIC_PROGRESS",
            Self::Progress => "PROGRESS",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
        }
    }
}

/// The validated form of [`ProfileSpec`]: what will actually be asked of LilyPond, checked against
/// one toolchain's [`Capabilities`].
///
/// A [`BuildProfile`] is deliberately not itself a `-d`-option-name-to-string map handed to
/// [`crate::cmdline::CommandLine`] unchecked: constructing one *is* the validation, so that a
/// `CommandLine` can assume every option it holds is real.
#[derive(Debug, Clone, PartialEq)]
pub struct BuildProfile {
    pub(crate) name: String,
    /// `None` asks LilyPond for its own default backend (`ps`); `Some` is validated against
    /// [`Capabilities::supports_backend`] and drives the derived format list.
    pub(crate) backend: Option<Backend>,
    /// Derived from `backend` (or empty, when `backend` is `None`); never taken independently.
    pub(crate) formats: Vec<String>,
    pub(crate) options: BTreeMap<String, DOptionValue>,
    pub(crate) loglevel: LogLevel,
    pub(crate) extra_args: Vec<String>,
}

/// The single natural `--formats` value for a backend, used when a profile names a backend but no
/// format — the four named profiles all work this way. `-dbackend=svg` alone leaves `--formats` at
/// its ps-oriented default and produces a spurious warning per output.
#[must_use]
pub fn default_format_for_backend(backend: &Backend) -> String {
    match backend {
        Backend::Svg => "svg".to_owned(),
        Backend::Ps | Backend::Cairo => "pdf".to_owned(),
        Backend::Other(name) => name.clone(),
    }
}

/// Every `--formats` value a backend can actually produce, for checking a caller's explicit
/// choice — as opposed to [`default_format_for_backend`], which picks *one* when nothing else is
/// said. Distinct functions because a profile that only names a backend gets exactly one format
/// (the natural default), while a profile or `--format` flag naming one explicitly is checked
/// against the wider set the backend genuinely supports.
#[must_use]
pub fn compatible_formats_for_backend(backend: &Backend) -> Vec<String> {
    match backend {
        Backend::Svg => vec!["svg".to_owned()],
        Backend::Ps => ["pdf", "ps", "png", "eps"].map(str::to_owned).to_vec(),
        Backend::Cairo => ["pdf", "png"].map(str::to_owned).to_vec(),
        Backend::Other(name) => vec![name.clone()],
    }
}

impl BuildProfile {
    /// The default profile: SVG output, point-and-click on.
    #[must_use]
    pub fn default_svg() -> Self {
        Self::named("default", Some(Backend::Svg), [("point-and-click", true)])
    }

    /// PDF output, point-and-click off — what a musician hands to a copyist.
    #[must_use]
    pub fn print() -> Self {
        Self::named("print", Some(Backend::Ps), [("point-and-click", false)])
    }

    /// SVG output with point-and-click, for the fast preview tier.
    ///
    /// It asks for neither `-dpreview` nor `-dcrop`: each also wants a PNG, which the SVG backend
    /// does not write, so every build with them warned `ignoring unsupported formats (png)`.
    ///
    /// # Point-and-click is **on**
    ///
    /// The preview profile is "SVG backend, point-and-click on": the whole point of a preview cheap
    /// enough to run on every save is that it also produces the [`crate::pointclick::SourceMap`] an
    /// editor's click-to-source needs. Leaving it off would make every preview build a build the
    /// IDE cannot use for that. It was off at first; `crates/lilybuild/CHANGELOG.md` records the
    /// change.
    #[must_use]
    pub fn preview() -> Self {
        Self::named("preview", Some(Backend::Svg), [("point-and-click", true)])
    }

    /// No output at all — the fastest way to answer "does this compile?"
    ///
    /// Verified empirically: `-dno-print-pages` runs every phase up to and including layout but
    /// skips the backend conversion entirely, producing no artifact and no
    /// "Converting to ..." phase, at exit `0` for a clean score. Recorded in `docs/BUILDS.md`.
    #[must_use]
    pub fn check() -> Self {
        Self::named("check", None, [("print-pages", false)])
    }

    fn named(
        name: &str,
        backend: Option<Backend>,
        options: impl IntoIterator<Item = (&'static str, bool)>,
    ) -> Self {
        let formats = backend
            .as_ref()
            .map(|backend| vec![default_format_for_backend(backend)])
            .unwrap_or_default();
        Self {
            name: name.to_owned(),
            backend,
            formats,
            options: options
                .into_iter()
                .map(|(name, value)| (name.to_owned(), DOptionValue::Bool(value)))
                .collect(),
            loglevel: LogLevel::default(),
            extra_args: Vec::new(),
        }
    }

    /// Validate a manifest's `[build.profiles.<name>]` against one toolchain.
    ///
    /// # Why `&Toolchain`
    ///
    /// Takes `&Toolchain` rather than `caps: &Capabilities`: an
    /// [`ValidationError::UnsupportedOption`] names the LilyPond version that rejected the option,
    /// and a bare `Capabilities` — which is a snapshot of what one binary supports, with no version
    /// of its own — cannot supply it. Every real call site already holds a `Toolchain` (a
    /// `Capabilities` is only ever reached through one), so this costs callers nothing and lets the
    /// error be complete.
    ///
    /// # Errors
    ///
    /// Every problem in the request: an unsupported backend, an unsupported `-d` option, or both, are
    /// all reported at once rather than one at a time as each is fixed.
    pub fn from_spec(
        name: &str,
        spec: &ProfileSpec,
        toolchain: &Toolchain,
    ) -> Result<Self, Vec<ValidationError>> {
        let caps: &Capabilities = toolchain.capabilities();
        let mut errors = Vec::new();

        let backend = spec.backend.as_deref().map(Backend::parse);
        if let Some(backend) = &backend {
            if !caps.supports_backend(backend) {
                errors.push(ValidationError::UnsupportedBackend {
                    backend: backend.clone(),
                    available: caps.backends().to_vec(),
                });
            }
        }

        let derived_formats = backend
            .as_ref()
            .map(|backend| vec![default_format_for_backend(backend)])
            .unwrap_or_default();
        if !spec.formats.is_empty() {
            if let Some(backend) = &backend {
                let compatible = compatible_formats_for_backend(backend);
                if spec
                    .formats
                    .iter()
                    .any(|format| !compatible.contains(format))
                {
                    errors.push(ValidationError::BackendFormatMismatch {
                        backend: backend.clone(),
                        formats: spec.formats.clone(),
                    });
                }
            }
        }
        let formats = if spec.formats.is_empty() {
            derived_formats
        } else {
            spec.formats.clone()
        };

        let mut options = BTreeMap::new();
        for (option_name, value) in &spec.options {
            if !caps.supports_option(option_name) {
                errors.push(ValidationError::UnsupportedOption {
                    name: option_name.clone(),
                    version: toolchain.version(),
                    replacement: None,
                });
                continue;
            }
            options.insert(option_name.clone(), DOptionValue::from(value.clone()));
        }

        if !errors.is_empty() {
            return Err(errors);
        }

        Ok(Self {
            name: name.to_owned(),
            backend,
            formats,
            options,
            loglevel: LogLevel::default(),
            extra_args: Vec::new(),
        })
    }

    /// This profile's name, as it appears in the manifest or as one of the four built-in names.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The backend this profile asks for, if it names one.
    #[must_use]
    pub const fn backend(&self) -> Option<&Backend> {
        self.backend.as_ref()
    }

    /// The derived format list.
    #[must_use]
    pub fn formats(&self) -> &[String] {
        &self.formats
    }

    /// Set the log level explicitly. Every build sets one rather than rely on LilyPond's own
    /// default.
    #[must_use]
    pub const fn with_loglevel(mut self, level: LogLevel) -> Self {
        self.loglevel = level;
        self
    }

    /// Add or replace a `-d` option, unchecked. Checking happens once, in
    /// [`crate::cmdline::CommandLine::build`], against the toolchain the request actually names.
    #[must_use]
    pub fn with_option(mut self, name: impl Into<String>, value: DOptionValue) -> Self {
        self.options.insert(name.into(), value);
        self
    }

    /// Load `path`, a `LilyPond` file, before the score: one more `-dinclude-settings`, which
    /// `LilyPond` accepts several times. It stands beside the `include-settings` option, so
    /// whatever sets that one — a probe, a performer — neither replaces it nor is replaced.
    ///
    /// The path is part of the build's cache key; the file's contents are not, so a file whose
    /// text changes needs a new name.
    #[must_use]
    pub fn with_global_settings(mut self, path: &str) -> Self {
        self.extra_args.push(format!("-dinclude-settings={path}"));
        self
    }

    /// The value of a `-d` option this profile sets, if it sets it.
    #[must_use]
    pub fn option(&self, name: &str) -> Option<&DOptionValue> {
        self.options.get(name)
    }

    /// Override this profile's backend and format list together, for a caller — `--format` on
    /// `lilyforge build` — that names a single output format explicitly.
    ///
    /// Deliberately takes both rather than deriving the format from the backend the way the named
    /// constructors do: a caller here already knows the concrete format it wants (`svg`, `pdf`, …)
    /// and the backend/format agreement is still checked, not bypassed, by
    /// [`crate::cmdline::CommandLine::build`] against [`compatible_formats_for_backend`] — a
    /// `format` that backend cannot actually produce is caught there, not reconciled here.
    #[must_use]
    pub fn with_format_override(mut self, backend: Backend, format: String) -> Self {
        self.backend = Some(backend);
        self.formats = vec![format];
        self
    }
}

/// What to build: an entry point's compilation unit, a validated profile, the toolchain to use,
/// and everything about where it runs.
#[derive(Debug, Clone)]
pub struct BuildRequest {
    /// The entry point and its transitive `\include` closure.
    pub unit: CompilationUnit,
    /// The absolute path of every file `unit` names, including its entry. See the module
    /// documentation for why this travels alongside the unit rather than being looked up from a
    /// live project.
    pub paths: BTreeMap<ProjectFileId, VfsPath>,
    /// The validated build profile.
    pub profile: BuildProfile,
    /// The LilyPond installation to run.
    pub toolchain: Toolchain,
    /// The directory LilyPond resolves relative paths against; set explicitly rather than
    /// inherited, because LilyPond's include resolution depends on it (`docs/PROJECTS.md` §3.2).
    pub working_dir: VfsPath,
    /// Where artifacts are written.
    pub output_dir: VfsPath,
    /// Absolute `-I` search paths, in order. Asserted absolute by
    /// [`crate::cmdline::CommandLine::build`].
    pub include_paths: Vec<VfsPath>,
    /// How long the build may run before it is killed. `None` uses
    /// [`crate::process::DEFAULT_TIMEOUT`].
    pub timeout: Option<Duration>,
    /// The trust policy's permission to run this build. `None` describes a build that may be
    /// inspected but not run: [`crate::process::Builder::run`] refuses it.
    pub approval: Option<crate::trust::Approval>,
}

impl BuildRequest {
    /// The absolute path of the entry point, from [`BuildRequest::paths`].
    #[must_use]
    pub fn entry_path(&self) -> Option<&VfsPath> {
        self.paths.get(&self.unit.entry)
    }

    /// A content hash of everything that determines this request's output, suitable as (part of) a
    /// cache key.
    ///
    /// Deliberately a method rather than a `Hash` impl: `CompilationUnit` and `Toolchain` do not
    /// derive `Hash` themselves (an id is only meaningful within its issuing index, and a
    /// toolchain's capabilities are a large structure not otherwise hashed), so this hashes the
    /// parts that are actually load-bearing for a cache key — every file's resolved path, the
    /// profile, the toolchain's binary and version, the output directory and the include paths —
    /// rather than deriving over fields that would not compare the way a cache needs.
    /// [`crate::cache`] combines this with the include closure's content hashes.
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        let mut hasher = FxHasher::default();
        self.unit.entry.as_raw().hash(&mut hasher);
        for file in &self.unit.files {
            file.as_raw().hash(&mut hasher);
            if let Some(path) = self.paths.get(file) {
                path.as_str().hash(&mut hasher);
            }
        }
        self.profile.name.hash(&mut hasher);
        self.profile
            .backend
            .as_ref()
            .map(Backend::name)
            .hash(&mut hasher);
        for format in &self.profile.formats {
            format.hash(&mut hasher);
        }
        for (name, value) in &self.profile.options {
            name.hash(&mut hasher);
            match value {
                DOptionValue::Bool(value) => value.hash(&mut hasher),
                DOptionValue::String(value) => value.hash(&mut hasher),
                DOptionValue::Integer(value) => value.hash(&mut hasher),
                DOptionValue::Float(value) => value.to_bits().hash(&mut hasher),
            }
        }
        self.profile.extra_args.hash(&mut hasher);
        // A result cached before the build loaded this file must not answer for one that does.
        if crate::backend::applies(&self.profile) {
            crate::backend::SOURCE.hash(&mut hasher);
        }
        self.toolchain.binary().as_str().hash(&mut hasher);
        self.toolchain.version().hash(&mut hasher);
        self.working_dir.as_str().hash(&mut hasher);
        self.output_dir.as_str().hash(&mut hasher);
        for path in &self.include_paths {
            path.as_str().hash(&mut hasher);
        }
        hasher.finish()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_named_profiles_derive_their_formats_from_their_backend() {
        assert_eq!(BuildProfile::default_svg().formats(), ["svg"]);
        assert_eq!(BuildProfile::print().formats(), ["pdf"]);
        assert_eq!(BuildProfile::preview().formats(), ["svg"]);
        assert!(BuildProfile::check().formats().is_empty());
        assert!(BuildProfile::check().backend().is_none());
    }

    #[test]
    fn the_preview_profile_asks_for_no_cut_files() {
        let preview = BuildProfile::preview();
        assert!(preview.option("preview").is_none());
        assert!(preview.option("crop").is_none());
    }

    #[test]
    fn every_backend_s_default_format_is_among_its_compatible_formats() {
        for backend in [Backend::Ps, Backend::Svg, Backend::Cairo] {
            let default = default_format_for_backend(&backend);
            let compatible = compatible_formats_for_backend(&backend);
            assert!(!compatible.is_empty(), "{backend}");
            assert!(
                compatible.contains(&default),
                "{backend}: {default} not in {compatible:?}"
            );
        }
    }
}
