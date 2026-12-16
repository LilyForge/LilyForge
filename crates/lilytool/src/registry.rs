// SPDX-License-Identifier: MIT OR Apache-2.0

//! Holding several LilyPond installations at once, and choosing between them.
//!
//! # Why several
//!
//! A `.ly` file carries a `\version` statement, and engravers keep old projects compiling against
//! the LilyPond they were written for while starting new ones on the current release. A tool that
//! supports one installation forces that choice on them. `lilybuild` resolves a project's
//! `\version` against this registry.
//!
//! # Not a singleton
//!
//! [`ToolchainRegistry`] is an ordinary value. There is no process-global instance, no `static`,
//! no `OnceLock`. The IDE owns one, the language server owns one, a test owns one, and none of them
//! can be surprised by another's discovery run. Nor is it internally synchronised: a component that
//! shares one across threads wraps it in its own lock, which it has to do anyway to decide what
//! consistency it needs. Adding a `RwLock` here would be speculative, and it would make
//! `discover(&mut self)` — the one operation that genuinely mutates — dishonest about doing so.

use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;

use crate::cache::CapabilityCache;
use crate::discovery::{
    DiscoveryOptions, DiscoveryReport, RejectedCandidate, ToolchainDiscovery, UnresolvedBinding,
};
use crate::error::Result;
use crate::identify::{LilyPondVersion, Toolchain};
use crate::registration::{canonical_binary, Registrations};

/// Which LilyPond a caller needs.
///
/// Deliberately three cases and no more. A project manifest says "exactly this one" or "this one or
/// newer"; a `\version` statement means the latter; a user who has not said means
/// [`VersionRequirement::Newest`]. A general constraint language — ranges, exclusions, caret
/// operators — would be a grammar to specify, document, parse and explain, for requirements nobody
/// has yet expressed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum VersionRequirement {
    /// This version and no other.
    Exact(LilyPondVersion),
    /// This version or newer.
    AtLeast(LilyPondVersion),
    /// Whichever is newest.
    Newest,
}

impl VersionRequirement {
    /// The requirement a `\version "2.24.0"` statement expresses.
    ///
    /// **At least**, not exactly: LilyPond's own convention is that a file declares the version it
    /// was written for and newer releases read it, with `convert-ly` bridging where they cannot.
    /// `lilybuild` owns that conversion; this is the reading it starts from.
    #[must_use]
    pub const fn for_version_statement(version: LilyPondVersion) -> Self {
        Self::AtLeast(version)
    }

    /// Whether `version` satisfies this requirement.
    #[must_use]
    pub fn is_satisfied_by(&self, version: LilyPondVersion) -> bool {
        match self {
            Self::Exact(wanted) => version == *wanted,
            Self::AtLeast(wanted) => version >= *wanted,
            Self::Newest => true,
        }
    }
}

impl std::fmt::Display for VersionRequirement {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Exact(version) => write!(f, "{version}"),
            Self::AtLeast(version) => write!(f, ">={version}"),
            Self::Newest => f.write_str("newest"),
        }
    }
}

/// Why a string is not a version requirement.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{text}` is not a version requirement: expected `newest`, `2.26.0` or `>=2.24`")]
pub struct RequirementParseError {
    /// The string as supplied.
    pub text: String,
}

impl std::str::FromStr for VersionRequirement {
    type Err = RequirementParseError;

    /// Parse `newest`, `*`, `2.26.0`, or `>=2.24`.
    ///
    /// The spellings a manifest and a command-line flag need, and no others. `*` is accepted
    /// alongside `newest` because it is what anybody who has used a package manager will try.
    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        let trimmed = text.trim();
        let failure = || RequirementParseError {
            text: text.to_owned(),
        };

        if trimmed.eq_ignore_ascii_case("newest") || trimmed == "*" {
            return Ok(Self::Newest);
        }
        if let Some(rest) = trimmed.strip_prefix(">=") {
            return rest
                .trim()
                .parse()
                .map(Self::AtLeast)
                .map_err(|_| failure());
        }
        trimmed.parse().map(Self::Exact).map_err(|_| failure())
    }
}

/// The LilyPond installations an application knows about.
///
/// # Examples
///
/// ```
/// use lilytool::{ToolchainRegistry, VersionRequirement};
/// use lilycore::vfs::VfsPath;
///
/// // An application owns its registry; there is no global one to reach for.
/// let cache = VfsPath::new("/tmp/lilyforge-cache")?;
/// let registry = ToolchainRegistry::new(cache);
///
/// // Nothing has been discovered yet, so nothing resolves — and saying so is not an error.
/// assert!(registry.is_empty());
/// assert!(registry.default().is_none());
/// assert!(registry.select(&VersionRequirement::Newest).is_none());
/// # Ok::<_, lilycore::error::CoreError>(())
/// ```
#[derive(Debug, Clone)]
pub struct ToolchainRegistry {
    cache_dir: VfsPath,
    toolchains: Vec<Toolchain>,
    rejected: Vec<RejectedCandidate>,
    unresolved: Vec<UnresolvedBinding>,
    /// What the user registered by hand. Held here so that [`ToolchainRegistry::all`]'s entries
    /// can be labelled and distinguished from automatic finds without a second lookup table in
    /// every consumer; the registry never writes it — see
    /// [`RegistrationStore`](crate::registration::RegistrationStore).
    registrations: Registrations,
    last_options: Option<DiscoveryOptions>,
}

impl ToolchainRegistry {
    /// An empty registry that will cache its probes under `cache_dir`.
    ///
    /// `cache_dir` is the platform cache directory — [`ConfigDirs::cache_dir`][dirs] — and the
    /// registry puts its entries in a named subdirectory of it, so that `lilybuild`'s artifact
    /// cache can live beside them without either being able to clear the other.
    ///
    /// [dirs]: lilycore::config::ConfigDirs::cache_dir
    #[must_use]
    pub const fn new(cache_dir: VfsPath) -> Self {
        Self {
            cache_dir,
            toolchains: Vec::new(),
            rejected: Vec::new(),
            unresolved: Vec::new(),
            registrations: Registrations {
                version: crate::registration::REGISTRATIONS_FORMAT_VERSION,
                entries: Vec::new(),
            },
            last_options: None,
        }
    }

    /// Adopt the user's manual registrations.
    ///
    /// Purely informational to this type: it labels entries and answers
    /// [`ToolchainRegistry::is_registered`]. Turning a registration into something discovery will
    /// actually probe is the caller's job, by putting
    /// [`Registrations::paths`](crate::registration::Registrations::paths) into
    /// [`DiscoveryOptions::explicit`] — which is also what gives a registered installation the
    /// [`DiscoverySource::Explicit`](crate::discovery::DiscoverySource::Explicit) precedence a
    /// path the user named should have.
    #[must_use]
    pub fn with_registrations(mut self, registrations: Registrations) -> Self {
        self.registrations = registrations;
        self
    }

    /// The manual registrations this registry was told about.
    #[must_use]
    pub const fn registrations(&self) -> &Registrations {
        &self.registrations
    }

    /// The user's own name for the installation at `path`, if they gave one.
    #[must_use]
    pub fn label_of(&self, path: &VfsPath) -> Option<&str> {
        self.registrations.label_of(path)
    }

    /// Whether `path` is one the user registered by hand, as opposed to one discovery found on its
    /// own.
    #[must_use]
    pub fn is_registered(&self, path: &VfsPath) -> bool {
        self.registrations.contains(path)
    }

    /// Populate the registry.
    ///
    /// **Blocks** while candidates are probed, up to `options.parallelism` at a time
    /// (contract AC-5). Cancellation is honoured between and within probes and kills the in-flight
    /// children (contract AC-3).
    ///
    /// Replaces the previous contents wholesale rather than merging: a second run exists to reflect
    /// a machine that has changed, and merging would keep an installation that has been uninstalled.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cancelled`](crate::ToolError::Cancelled) if the token was cancelled, and
    /// [`ToolError::Core`](crate::ToolError::Core) if the filesystem failed. **A candidate that is
    /// not a usable LilyPond is not an error**: it lands in [`ToolchainRegistry::rejected`].
    pub fn discover(
        &mut self,
        options: &DiscoveryOptions,
        token: &CancellationToken,
    ) -> Result<()> {
        let report = self.discovery()?.discover(options, token)?;
        self.absorb(report);
        self.last_options = Some(options.clone());
        Ok(())
    }

    /// Clear the capability cache and discover again.
    ///
    /// What `lilyforge toolchain refresh` does. Uses the options of the last
    /// [`ToolchainRegistry::discover`], or the defaults if there has not been one.
    ///
    /// **Blocks**; see [`ToolchainRegistry::discover`].
    ///
    /// # Errors
    ///
    /// As [`ToolchainRegistry::discover`], plus [`ToolError::Cache`](crate::ToolError::Cache) if
    /// the cache directory exists and cannot be listed.
    pub fn refresh(&mut self, token: &CancellationToken) -> Result<()> {
        let removed = self.cache()?.clear()?;
        tracing::info!(removed, "cleared the capability cache");

        let options = self.last_options.clone().unwrap_or_default();
        self.discover(&options, token)
    }

    /// Every installation, newest first, and within a version by discovery precedence.
    ///
    /// The ordering is the whole reason [`ToolchainRegistry::default`] can be a one-liner: the
    /// answer to "which one should we use?" is the first element.
    #[must_use]
    pub fn all(&self) -> &[Toolchain] {
        &self.toolchains
    }

    /// The candidates that were probed and rejected, with their reasons.
    #[must_use]
    pub fn rejected(&self) -> &[RejectedCandidate] {
        &self.rejected
    }

    /// Paths a user named that resolved to no executable at all.
    ///
    /// Distinct from [`ToolchainRegistry::rejected`], which holds candidates that were executed and
    /// refused. See [`UnresolvedBinding`].
    #[must_use]
    pub fn unresolved(&self) -> &[UnresolvedBinding] {
        &self.unresolved
    }

    /// The installation to use when nobody has said which.
    ///
    /// The newest, and among equals the one found by the highest-precedence layer — so an
    /// explicitly configured 2.26 beats a 2.26 that merely happened to be on `PATH`, and both beat
    /// a 2.24 anywhere.
    #[must_use]
    pub fn default(&self) -> Option<&Toolchain> {
        self.toolchains.first()
    }

    /// The newest installation satisfying `requirement`, or `None` if none does.
    #[must_use]
    pub fn select(&self, requirement: &VersionRequirement) -> Option<&Toolchain> {
        self.toolchains
            .iter()
            .find(|toolchain| requirement.is_satisfied_by(toolchain.version()))
    }

    /// The installation at `path`, if it is one of these.
    #[must_use]
    pub fn by_path(&self, path: &VfsPath) -> Option<&Toolchain> {
        self.toolchains
            .iter()
            .find(|toolchain| toolchain.binary() == path)
    }

    /// How many installations are known.
    #[must_use]
    pub fn len(&self) -> usize {
        self.toolchains.len()
    }

    /// Whether none are.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.toolchains.is_empty()
    }

    /// Where the capability cache lives.
    #[must_use]
    pub const fn cache_dir(&self) -> &VfsPath {
        &self.cache_dir
    }

    /// Adopt a set of already-identified installations.
    ///
    /// For a caller that identified them itself — the CLI's `--lilypond` flag does, because a path
    /// the user named should be reported by name whether or not it is usable — and for building a
    /// registry in a test without a LilyPond anywhere.
    pub fn insert_all(&mut self, toolchains: impl IntoIterator<Item = Toolchain>) {
        self.toolchains.extend(toolchains);
        self.sort();
    }

    fn absorb(&mut self, report: DiscoveryReport) {
        self.toolchains = report.toolchains;
        self.rejected = report.rejected;
        self.unresolved = report.unresolved;
        self.sort();
    }

    /// Newest first; within a version, by discovery precedence; within both, by path, so that the
    /// order is total and two runs on one machine agree.
    fn sort(&mut self) {
        self.toolchains.sort_by(|left, right| {
            right
                .version()
                .cmp(&left.version())
                .then_with(|| left.discovered_via().cmp(&right.discovered_via()))
                .then_with(|| left.binary().cmp(right.binary()))
        });
        // Deduplicate on the **canonical** path, not the literal string:
        // `insert_all` is how a manually registered installation enters the registry, and
        // `/usr/local/bin/lilypond` pointing at an installation automatic discovery already found
        // is one installation, not two. `sort` above has already ordered equal versions by
        // discovery precedence, so the survivor is the higher-precedence occurrence — the same
        // rule `ToolchainDiscovery::candidates` applies to its own enumeration.
        self.toolchains.dedup_by(|left, right| {
            left.binary() == right.binary()
                || canonical_binary(left.binary()) == canonical_binary(right.binary())
        });
    }

    fn cache(&self) -> Result<CapabilityCache> {
        CapabilityCache::under(&self.cache_dir)
    }

    fn discovery(&self) -> Result<ToolchainDiscovery> {
        Ok(ToolchainDiscovery::new().with_cache(self.cache()?))
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use crate::discovery::DiscoverySource;

    use super::*;

    #[test]
    fn a_requirement_round_trips_through_its_own_spelling() {
        for text in ["newest", ">=2.24.0", "2.26.0"] {
            let requirement: VersionRequirement = text.parse().unwrap();
            assert_eq!(requirement.to_string(), text, "{text}");
        }
    }

    #[test]
    fn the_spellings_a_manifest_and_a_flag_use_are_accepted() {
        assert_eq!(
            "*".parse::<VersionRequirement>().unwrap(),
            VersionRequirement::Newest
        );
        assert_eq!(
            "NEWEST".parse::<VersionRequirement>().unwrap(),
            VersionRequirement::Newest
        );
        assert_eq!(
            ">= 2.24".parse::<VersionRequirement>().unwrap(),
            VersionRequirement::AtLeast(LilyPondVersion::new(2, 24, 0))
        );
        assert_eq!(
            " 2.26.0 ".parse::<VersionRequirement>().unwrap(),
            VersionRequirement::Exact(LilyPondVersion::new(2, 26, 0))
        );
    }

    #[test]
    fn nonsense_is_refused_and_says_what_was_expected() {
        let error = "twenty-six".parse::<VersionRequirement>().unwrap_err();
        assert_eq!(error.text, "twenty-six");
        assert!(error.to_string().contains(">=2.24"), "{error}");
        assert!(">2.24".parse::<VersionRequirement>().is_err());
        assert!("".parse::<VersionRequirement>().is_err());
    }

    #[test]
    fn a_version_statement_is_a_lower_bound_not_an_equality() {
        let requirement = VersionRequirement::for_version_statement(LilyPondVersion::new(2, 24, 0));
        assert!(requirement.is_satisfied_by(LilyPondVersion::new(2, 24, 0)));
        assert!(requirement.is_satisfied_by(LilyPondVersion::new(2, 26, 0)));
        assert!(!requirement.is_satisfied_by(LilyPondVersion::new(2, 22, 2)));
    }

    #[test]
    fn an_exact_requirement_is_exact() {
        let requirement = VersionRequirement::Exact(LilyPondVersion::new(2, 24, 0));
        assert!(requirement.is_satisfied_by(LilyPondVersion::new(2, 24, 0)));
        assert!(!requirement.is_satisfied_by(LilyPondVersion::new(2, 24, 4)));
        assert!(!requirement.is_satisfied_by(LilyPondVersion::new(2, 26, 0)));
    }

    #[test]
    fn newest_is_satisfied_by_anything() {
        assert!(VersionRequirement::Newest.is_satisfied_by(LilyPondVersion::new(1, 0, 0)));
    }

    /// A registry holding the versions named, all found on `PATH`.
    fn synthetic(versions: &[(&str, LilyPondVersion)]) -> ToolchainRegistry {
        let mut registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        registry.insert_all(versions.iter().map(|(binary, version)| {
            Toolchain::synthetic(binary, *version, DiscoverySource::Path)
        }));
        registry
    }

    fn versions(registry: &ToolchainRegistry) -> Vec<String> {
        registry
            .all()
            .iter()
            .map(|toolchain| toolchain.version().to_string())
            .collect()
    }

    #[test]
    fn installations_are_ordered_newest_first() {
        let registry = synthetic(&[
            ("/a/lilypond", LilyPondVersion::new(2, 24, 0)),
            ("/b/lilypond", LilyPondVersion::new(2, 100, 0)),
            ("/c/lilypond", LilyPondVersion::new(2, 26, 0)),
            ("/d/lilypond", LilyPondVersion::new(2, 24, 4)),
        ]);
        // Not lexicographic: 2.100.0 is the newest, and "2.100.0" < "2.26.0" as text.
        assert_eq!(
            versions(&registry),
            ["2.100.0", "2.26.0", "2.24.4", "2.24.0"]
        );
    }

    #[test]
    fn among_equal_versions_the_higher_precedence_layer_wins() {
        let mut registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        let version = LilyPondVersion::new(2, 26, 0);
        registry.insert_all([
            Toolchain::synthetic(
                "/platform/lilypond",
                version,
                DiscoverySource::PlatformLocation,
            ),
            Toolchain::synthetic("/explicit/lilypond", version, DiscoverySource::Explicit),
            Toolchain::synthetic("/path/lilypond", version, DiscoverySource::Path),
        ]);
        assert_eq!(
            registry
                .default()
                .map(|toolchain| toolchain.binary().as_str().to_owned()),
            Some("/explicit/lilypond".to_owned())
        );
    }

    #[test]
    fn a_requirement_resolves_against_the_registry() {
        let registry = synthetic(&[
            ("/a/lilypond", LilyPondVersion::new(2, 24, 0)),
            ("/b/lilypond", LilyPondVersion::new(2, 26, 0)),
            ("/c/lilypond", LilyPondVersion::new(2, 25, 28)),
        ]);

        let picked = |requirement: VersionRequirement| {
            registry
                .select(&requirement)
                .map(|toolchain| toolchain.version().to_string())
        };

        // The newest satisfying the bound, not the first that happens to match.
        assert_eq!(
            picked(VersionRequirement::Newest),
            Some("2.26.0".to_owned())
        );
        assert_eq!(
            picked(VersionRequirement::AtLeast(LilyPondVersion::new(2, 24, 0))),
            Some("2.26.0".to_owned())
        );
        assert_eq!(
            picked(VersionRequirement::Exact(LilyPondVersion::new(2, 24, 0))),
            Some("2.24.0".to_owned())
        );
        assert_eq!(
            picked(VersionRequirement::Exact(LilyPondVersion::new(2, 24, 4))),
            None
        );
        assert_eq!(
            picked(VersionRequirement::AtLeast(LilyPondVersion::new(3, 0, 0))),
            None
        );
    }

    #[test]
    fn an_installation_is_findable_by_its_path() {
        let registry = synthetic(&[("/opt/lily/bin/lilypond", LilyPondVersion::new(2, 26, 0))]);
        let path = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
        assert_eq!(
            registry.by_path(&path).map(Toolchain::version),
            Some(LilyPondVersion::new(2, 26, 0))
        );
        assert!(registry
            .by_path(&VfsPath::new("/elsewhere/lilypond").unwrap())
            .is_none());
    }

    #[test]
    fn the_same_binary_inserted_twice_is_held_once() {
        let mut registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        let version = LilyPondVersion::new(2, 26, 0);
        registry.insert_all([Toolchain::synthetic(
            "/a/lilypond",
            version,
            DiscoverySource::Path,
        )]);
        registry.insert_all([Toolchain::synthetic(
            "/a/lilypond",
            version,
            DiscoverySource::Path,
        )]);
        assert_eq!(registry.len(), 1);
    }

    /// An installation's identity is its canonical path. `ToolchainDiscovery::candidates` has
    /// always deduplicated by canonical path, but `insert_all` — the way a *manual registration*
    /// enters the registry — used to compare the literal binary string, so registering an alias of
    /// an already-discovered installation would have shown one installation as two unrelated ones.
    ///
    /// A real filesystem, not the in-memory one: `canonical_binary` resolves symlinks through the
    /// operating system, and against a `MemoryFileSystem` it is correctly the identity, so this
    /// property cannot be observed there at all.
    #[test]
    fn an_alias_of_an_already_known_installation_is_held_once() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("lilypond");
        std::fs::write(&real, "#!/bin/sh\n").unwrap();
        let alias = dir.path().join("lilypond-alias");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, &alias).unwrap();
        #[cfg(not(unix))]
        std::fs::copy(&real, &alias).unwrap();

        let mut registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        let version = LilyPondVersion::new(2, 26, 0);
        registry.insert_all([Toolchain::synthetic(
            real.to_str().unwrap(),
            version,
            DiscoverySource::PlatformLocation,
        )]);
        registry.insert_all([Toolchain::synthetic(
            alias.to_str().unwrap(),
            version,
            DiscoverySource::Explicit,
        )]);

        // On Unix the alias resolves to the same installation, so one row survives — the
        // higher-precedence (explicitly registered) occurrence, per `sort`'s own ordering. On a
        // platform with no symlink, the copy really is a second file and two rows is correct.
        #[cfg(unix)]
        {
            assert_eq!(registry.len(), 1, "{:?}", registry.all());
            assert_eq!(
                registry.all()[0].discovered_via(),
                DiscoverySource::Explicit
            );
        }
        #[cfg(not(unix))]
        assert_eq!(registry.len(), 2);
    }

    #[test]
    fn registrations_supply_labels_without_the_registry_writing_them() {
        let mut registrations = Registrations::new();
        let path = VfsPath::new("/opt/lily/bin/lilypond").unwrap();
        registrations.register(&path, Some("stable".to_owned()));

        let registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap())
            .with_registrations(registrations);

        assert_eq!(registry.label_of(&path), Some("stable"));
        assert!(registry.is_registered(&path));
        assert!(!registry.is_registered(&VfsPath::new("/elsewhere/lilypond").unwrap()));
    }

    #[test]
    fn an_empty_registry_resolves_nothing_and_says_so_without_failing() {
        let registry = ToolchainRegistry::new(VfsPath::new("/tmp/cache").unwrap());
        assert!(registry.is_empty());
        assert_eq!(registry.len(), 0);
        assert!(registry.default().is_none());
        assert!(registry.select(&VersionRequirement::Newest).is_none());
        assert!(registry
            .by_path(&VfsPath::new("/usr/bin/lilypond").unwrap())
            .is_none());
        assert!(registry.rejected().is_empty());
        assert!(registry.unresolved().is_empty());
    }
}
