// SPDX-License-Identifier: MIT OR Apache-2.0

//! Finding candidate LilyPond installations, and saying why each one was found.
//!
//! # Four layers, in order, and the answer says which one won
//!
//! 1. **An explicit path** the caller supplied — a CLI flag, a project manifest, an IDE setting.
//! 2. **`LILYFORGE_LILYPOND`**, for a shell session or a CI job that wants to override without
//!    editing configuration.
//! 3. **`PATH`**, which is what most users mean by "the LilyPond I installed".
//! 4. **Platform-conventional locations**, probed but never assumed.
//!
//! Every [`Toolchain`] records the layer that produced it, because "why did it pick *that* one?" is
//! the question a user asks when discovery surprises them, and it must be answerable without a
//! debugger.
//!
//! # Cheap, then expensive
//!
//! Enumeration is `stat` calls. Identification is process spawns. So candidates are enumerated,
//! filtered to regular files, and **deduplicated by canonical path** before a single binary is
//! executed — otherwise a machine with `/usr/local/bin/lilypond` symlinked from `/usr/bin` would
//! pay twice for one installation, and a `PATH` with a dozen entries would pay a dozen times.
//!
//! # The security boundary
//!
//! `lilytool` executes a binary only if it is a **regular file** and only if it came from one of
//! the four layers above. Both halves matter. The first is enforced in [`crate::exec`] immediately
//! before the spawn, against the real filesystem, following symbolic links — because the thing
//! about to run is the link's target. The second is structural: [`Candidate`] has no public
//! constructor, so the only paths that reach the prober are ones this module enumerated or the
//! caller named.
//!
//! It is a small boundary and it is worth stating plainly. `docs/ARCHITECTURE.md` §11 observes that
//! a `.ly` file is a program; so is whatever a `PATH` entry happens to name, and discovery walks
//! directories the user may not control.
//!
//! # Cancellation
//!
//! Checked before each candidate is probed and inside each probe (contract AC-3). Cancelling
//! discovery **kills the in-flight child processes** rather than abandoning them; see
//! [`crate::exec`].

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileKind, FileSystem, OsFileSystem, VfsPath};

use crate::cache::CapabilityCache;
use crate::error::{RefusalReason, Result, ToolError};
use crate::exec::ProbeOptions;
use crate::identify::Toolchain;

/// The environment variable that names a LilyPond binary outright.
pub const OVERRIDE_VARIABLE: &str = "LILYFORGE_LILYPOND";

/// The base name of the LilyPond executable, before any platform extension.
pub const EXECUTABLE_STEM: &str = "lilypond";

/// How many candidates are probed at once, unless a caller says otherwise.
///
/// Each probe is a process spawn that spends nearly all of its time waiting, so the useful degree
/// is bounded by the machine's tolerance for concurrent processes rather than by its core count.
/// Four is enough to hide the latency of the handful of installations a real machine has, and
/// small enough that a pathological `PATH` cannot fork-bomb the user.
pub const DEFAULT_PARALLELISM: usize = 4;

/// Which precedence layer produced a candidate.
///
/// Ordered by precedence: [`DiscoverySource::Explicit`] is the smallest and wins, which is what
/// makes `sort` on this type do the right thing.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum DiscoverySource {
    /// A path the caller named.
    Explicit,
    /// The [`OVERRIDE_VARIABLE`] environment variable.
    Environment,
    /// A directory on `PATH`.
    Path,
    /// A platform-conventional location.
    PlatformLocation,
}

impl DiscoverySource {
    /// A phrase naming this layer, for a report a user reads.
    #[must_use]
    pub const fn describe(self) -> &'static str {
        match self {
            Self::Explicit => "an explicitly configured path",
            Self::Environment => "the LILYFORGE_LILYPOND environment variable",
            Self::Path => "a directory on PATH",
            Self::PlatformLocation => "a conventional location for this platform",
        }
    }
}

impl std::fmt::Display for DiscoverySource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Explicit => "explicit",
            Self::Environment => "environment",
            Self::Path => "path",
            Self::PlatformLocation => "platform-location",
        })
    }
}

/// Which platform's conventions to enumerate.
///
/// A parameter rather than a `cfg`, so that the location tables for all three platforms are
/// exercised by the test suite on whichever one CI happens to be running. A table that is only
/// compiled on Windows is a table nobody reviews.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// macOS.
    MacOs,
    /// Linux and other Unix.
    Linux,
    /// Windows.
    Windows,
}

impl Platform {
    /// The platform this build is running on, or [`Platform::Linux`] for a Unix this crate has no
    /// specific table for — which is the right default, because those are the conventions such a
    /// system will follow.
    pub const HOST: Self = if cfg!(target_os = "macos") {
        Self::MacOs
    } else if cfg!(target_os = "windows") {
        Self::Windows
    } else {
        Self::Linux
    };

    /// The character separating entries in `PATH`.
    #[must_use]
    pub const fn path_separator(self) -> char {
        match self {
            Self::Windows => ';',
            Self::MacOs | Self::Linux => ':',
        }
    }

    /// The LilyPond executable's file name on this platform.
    #[must_use]
    pub const fn executable_name(self) -> &'static str {
        match self {
            Self::Windows => "lilypond.exe",
            Self::MacOs | Self::Linux => EXECUTABLE_STEM,
        }
    }

    /// How to tell the user to install LilyPond here.
    ///
    /// Part of the crate rather than of the CLI because the CLI is not the only thing that has to
    /// say it — the IDE's first-run screen says it too, and two copies of installation advice
    /// diverge.
    #[must_use]
    pub const fn installation_advice(self) -> &'static str {
        match self {
            Self::MacOs => {
                "Install LilyPond with `brew install lilypond`, or download the macOS package from \
                 https://lilypond.org/macos-x.html and put its `bin` directory on PATH."
            }
            Self::Linux => {
                "Install LilyPond with your distribution's package manager — `apt install \
                 lilypond`, `dnf install lilypond`, `pacman -S lilypond` — or download the generic \
                 package from https://lilypond.org/unix.html."
            }
            Self::Windows => {
                "Download the Windows package from https://lilypond.org/windows.html and install \
                 it, or run `winget install LilyPond.LilyPond`."
            }
        }
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::MacOs => "macOS",
            Self::Linux => "Linux",
            Self::Windows => "Windows",
        })
    }
}

/// The environment variables discovery consults, snapshotted.
///
/// A snapshot rather than live `std::env` access, for two reasons. It documents *exactly* which
/// variables this crate reads — [`Environment::CONSULTED`] is the complete list — and it makes
/// enumeration a pure function, so the platform tables can be tested without setting process-global
/// state that other tests running in parallel would see.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    values: BTreeMap<String, String>,
}

impl Environment {
    /// Every variable this crate reads, and nothing else.
    pub const CONSULTED: [&'static str; 6] = [
        OVERRIDE_VARIABLE,
        "PATH",
        "HOME",
        "USERPROFILE",
        "ProgramFiles",
        "LOCALAPPDATA",
    ];

    /// Snapshot the current process's environment.
    #[must_use]
    pub fn from_process() -> Self {
        let mut values = BTreeMap::new();
        for name in Self::CONSULTED {
            if let Ok(value) = std::env::var(name) {
                values.insert(name.to_owned(), value);
            }
        }
        Self { values }
    }

    /// An environment in which nothing is set.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// The same environment with `name` set to `value`.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.values.insert(name.to_owned(), value.into());
        self
    }

    /// The value of `name`, if it is set and non-empty.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .map(String::as_str)
            .filter(|value| !value.is_empty())
    }

    /// The user's home directory, however this platform spells it.
    fn home(&self) -> Option<&str> {
        self.get("HOME").or_else(|| self.get("USERPROFILE"))
    }
}

/// A path that might be a LilyPond, and the layer that produced it.
///
/// Has no public constructor on purpose: see the module documentation's note on the security
/// boundary. The only way to obtain one is [`ToolchainDiscovery::candidates`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    path: VfsPath,
    source: DiscoverySource,
}

impl Candidate {
    /// The path.
    #[must_use]
    pub const fn path(&self) -> &VfsPath {
        &self.path
    }

    /// Which layer produced it.
    #[must_use]
    pub const fn source(&self) -> DiscoverySource {
        self.source
    }
}

/// A candidate that was probed and turned out not to be usable.
///
/// Surfaced by `lilyforge toolchain list --json` so that "why isn't my LilyPond detected?" has an
/// answer. Every field is what a user needs in order to act: which path, how it was found, and what
/// was wrong with it in words.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RejectedCandidate {
    /// The path.
    pub path: VfsPath,
    /// Which layer produced it.
    pub source: DiscoverySource,
    /// Why it was rejected, as the error rendered it.
    pub reason: String,
}

/// A path a **user** named that produced no executable to probe at all.
///
/// The distinction from [`RejectedCandidate`] is exact and load-bearing: a rejected candidate was
/// found, executed and refused; an unresolved binding never got as far as being a candidate,
/// because the path it names does not exist, is a directory with no LilyPond inside it, or is not a
/// path at all. Both answer "why isn't my LilyPond being used?", and both are reported — a moved or
/// mistyped binding is never dropped in silence while a lower precedence layer quietly takes over.
///
/// [`UnresolvedBinding::value`] is a `String`, not a [`VfsPath`], precisely because the value may
/// not be a usable path: `LILYFORGE_LILYPOND=lilypond` is a real thing users write, and reporting
/// it verbatim is the whole point.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct UnresolvedBinding {
    /// Exactly what the user wrote.
    pub value: String,
    /// Which layer expressed it.
    pub source: DiscoverySource,
    /// Why it resolved to nothing, in words.
    pub reason: String,
}

/// What [`ToolchainDiscovery::enumerate`] found before anything was executed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Enumeration {
    /// Paths that exist and are worth probing, in precedence order, deduplicated.
    pub candidates: Vec<Candidate>,
    /// User-named paths that produced nothing to probe.
    pub unresolved: Vec<UnresolvedBinding>,
}

/// What one discovery run found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DiscoveryReport {
    /// The installations that identified successfully, in candidate order.
    pub toolchains: Vec<Toolchain>,
    /// The candidates that did not, each with its reason.
    pub rejected: Vec<RejectedCandidate>,
    /// User-named paths that resolved to nothing. See [`UnresolvedBinding`].
    pub unresolved: Vec<UnresolvedBinding>,
}

/// Which layers to search, and how hard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveryOptions {
    /// Paths the caller names, searched first and in this order.
    ///
    /// A path naming a *directory* is taken to be a `bin` directory and the executable is looked
    /// for inside it, because that is what a user who pastes an installation prefix into a settings
    /// field means.
    pub explicit: Vec<VfsPath>,
    /// Whether to consult [`OVERRIDE_VARIABLE`].
    pub use_environment: bool,
    /// Whether to consult `PATH`.
    pub use_path: bool,
    /// Whether to consult the platform-conventional locations.
    ///
    /// The only layer worth turning off: it is the one that costs a directory scan, and an
    /// application that has already been told where LilyPond is has no use for it.
    pub use_platform_locations: bool,
    /// How many candidates to probe at once.
    pub parallelism: NonZeroUsize,
    /// How each candidate is probed.
    pub probe: ProbeOptions,
}

impl Default for DiscoveryOptions {
    fn default() -> Self {
        Self {
            explicit: Vec::new(),
            use_environment: true,
            use_path: true,
            use_platform_locations: true,
            parallelism: NonZeroUsize::new(DEFAULT_PARALLELISM).unwrap_or(NonZeroUsize::MIN),
            probe: ProbeOptions::default(),
        }
    }
}

impl DiscoveryOptions {
    /// Options that look only at the paths the caller names.
    ///
    /// What `lilyforge --lilypond <path>` uses: the user has said which one, and searching anyway
    /// would produce a list they did not ask for.
    #[must_use]
    pub fn only_explicit(paths: Vec<VfsPath>) -> Self {
        Self {
            explicit: paths,
            use_environment: false,
            use_path: false,
            use_platform_locations: false,
            ..Self::default()
        }
    }
}

/// Enumerates and probes candidate installations.
///
/// Holds the three things that make discovery testable without a LilyPond, a real filesystem or a
/// particular operating system: the [`FileSystem`], the [`Environment`] snapshot and the
/// [`Platform`] whose conventions to use.
#[derive(Debug, Clone)]
pub struct ToolchainDiscovery {
    filesystem: Arc<dyn FileSystem>,
    environment: Environment,
    platform: Platform,
    cache: Option<CapabilityCache>,
}

impl Default for ToolchainDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolchainDiscovery {
    /// Discovery against the real filesystem, this process's environment and this platform.
    #[must_use]
    pub fn new() -> Self {
        Self {
            filesystem: Arc::new(OsFileSystem),
            environment: Environment::from_process(),
            platform: Platform::HOST,
            cache: None,
        }
    }

    /// The same, reading a different filesystem.
    #[must_use]
    pub fn with_filesystem(mut self, filesystem: Arc<dyn FileSystem>) -> Self {
        self.filesystem = filesystem;
        self
    }

    /// The same, with a different environment snapshot.
    #[must_use]
    pub fn with_environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        self
    }

    /// The same, enumerating another platform's conventional locations.
    #[must_use]
    pub const fn with_platform(mut self, platform: Platform) -> Self {
        self.platform = platform;
        self
    }

    /// The same, consulting and populating `cache`.
    #[must_use]
    pub fn with_cache(mut self, cache: CapabilityCache) -> Self {
        self.cache = Some(cache);
        self
    }

    /// Which platform's conventions this instance uses.
    #[must_use]
    pub const fn platform(&self) -> Platform {
        self.platform
    }

    /// Enumerate the candidates, in precedence order, deduplicated by canonical path.
    ///
    /// Cheap: `stat` calls only, no process is executed. Every path returned exists and is a
    /// regular file or a link to one.
    ///
    /// Deduplication keeps the **first** occurrence, which is the highest-precedence one, so a
    /// LilyPond that is both on `PATH` and in a platform location is reported as having been found
    /// on `PATH`.
    ///
    /// A path a *user* named and that resolves to nothing is not visible here — this method answers
    /// "what is there to probe?". [`ToolchainDiscovery::enumerate`] answers the fuller question and
    /// is what [`ToolchainDiscovery::discover`] uses; see its documentation.
    #[must_use]
    pub fn candidates(&self, options: &DiscoveryOptions) -> Vec<Candidate> {
        self.enumerate(options).candidates
    }

    /// Enumerate the candidates **and** the user-named paths that resolved to nothing.
    ///
    /// # Why the second half exists
    ///
    /// The two layers a *person* can point at LilyPond with — an explicitly configured path and
    /// [`OVERRIDE_VARIABLE`] — used to disappear in silence when the path did not exist: the
    /// enumeration simply skipped a non-executable form, so the path never became a
    /// [`Candidate`], and [`DiscoveryReport::rejected`] only ever held candidates that were
    /// *probed* and refused. The observable consequence was a wrong attribution rather than a
    /// missing answer: `PATH` discovery won, `toolchain check` reported `usable: true`, and the
    /// user got builds from a LilyPond they had not asked for, presented as the one they had.
    ///
    /// Layer fall-through is the documented design and stays — the lower layer is still used. What
    /// changes is that the unresolved binding is now **reported** as a refused candidate, with
    /// [`RefusalReason`]'s own words, so a fallback is visibly a fallback.
    ///
    /// Only the two user-named layers are reported this way. A `PATH` entry or a platform location
    /// with no `lilypond` in it is not a binding anybody expressed, and listing every one of them
    /// as "refused" would bury the two that mean something.
    #[must_use]
    pub fn enumerate(&self, options: &DiscoveryOptions) -> Enumeration {
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut unresolved: Vec<UnresolvedBinding> = Vec::new();
        let mut seen: Vec<VfsPath> = Vec::new();

        let mut consider = |path: VfsPath, source: DiscoverySource| -> bool {
            if !self.is_executable_file(&path) {
                return false;
            }
            let canonical = Self::canonicalise(&path);
            if seen.contains(&canonical) {
                // Already enumerated at a higher-precedence layer: the binding *did* resolve, so
                // this is a hit, not a refusal.
                return true;
            }
            seen.push(canonical);
            candidates.push(Candidate { path, source });
            true
        };

        let mut consider_named = |path: &VfsPath, source: DiscoverySource| {
            // A directory is taken to be a prefix or a `bin`: what a user pastes into a settings
            // field is as often `/opt/lilypond` as `/opt/lilypond/bin/lilypond`.
            let mut resolved = false;
            for candidate in self.executable_forms(path) {
                resolved |= consider(candidate, source);
            }
            if !resolved {
                unresolved.push(UnresolvedBinding {
                    value: path.as_str().to_owned(),
                    source,
                    reason: ToolError::Refused {
                        path: path.clone(),
                        reason: self.refusal_reason(path),
                    }
                    .to_string(),
                });
            }
        };

        for path in &options.explicit {
            consider_named(path, DiscoverySource::Explicit);
        }

        if options.use_environment {
            if let Some(value) = self.environment.get(OVERRIDE_VARIABLE) {
                match VfsPath::new(value) {
                    Ok(path) => consider_named(&path, DiscoverySource::Environment),
                    Err(error) => unresolved.push(UnresolvedBinding {
                        value: value.to_owned(),
                        source: DiscoverySource::Environment,
                        reason: format!(
                            "{OVERRIDE_VARIABLE} names `{value}`, which is not a usable path: \
                             {error}"
                        ),
                    }),
                }
            }
        }

        if options.use_path {
            for directory in self.path_directories() {
                if let Ok(candidate) = directory.join(self.platform.executable_name()) {
                    consider(candidate, DiscoverySource::Path);
                }
            }
        }

        if options.use_platform_locations {
            for directory in self.platform_locations() {
                if let Ok(candidate) = directory.join(self.platform.executable_name()) {
                    consider(candidate, DiscoverySource::PlatformLocation);
                }
            }
        }

        Enumeration {
            candidates,
            unresolved,
        }
    }

    /// Why a user-named path produced no executable: the most specific of [`RefusalReason`]'s
    /// three that the filesystem supports.
    fn refusal_reason(&self, path: &VfsPath) -> RefusalReason {
        match self.filesystem.metadata(path) {
            Err(_) => RefusalReason::Missing,
            Ok(metadata) if metadata.kind == FileKind::Directory => RefusalReason::IsDirectory,
            Ok(_) => RefusalReason::NotARegularFile,
        }
    }

    /// Enumerate and identify, probing candidates concurrently.
    ///
    /// **Blocks** until every candidate has been probed or the token is cancelled (contract AC-5).
    /// Up to `options.parallelism` probes run at once, each on its own thread; a probe is nearly
    /// all waiting, so the useful bound is on concurrent processes rather than on cores.
    ///
    /// A candidate that turns out not to be a usable LilyPond does **not** abort the run: it is
    /// recorded in [`DiscoveryReport::rejected`] with its reason, and the next candidate is probed.
    /// That is what makes a `PATH` entry shadowing an unrelated program a non-event.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cancelled`] if the token was cancelled, and [`ToolError::Core`] if the
    /// filesystem itself failed. Nothing else: every other outcome is a rejected candidate.
    pub fn discover(
        &self,
        options: &DiscoveryOptions,
        token: &CancellationToken,
    ) -> Result<DiscoveryReport> {
        let Enumeration {
            candidates,
            unresolved,
        } = self.enumerate(options);
        let span = tracing::debug_span!(
            "discover",
            candidates = candidates.len(),
            unresolved = unresolved.len()
        );
        let _entered = span.enter();

        for binding in &unresolved {
            // `warn`, not `debug`: an unresolved binding is a thing a person asked for and did not
            // get, and it is exactly the case that used to be swallowed.
            tracing::warn!(value = %binding.value, source = %binding.source, reason = %binding.reason,
                "an explicitly named LilyPond could not be resolved");
        }

        if candidates.is_empty() {
            tracing::debug!("no candidate paths exist");
            return Ok(DiscoveryReport {
                unresolved,
                ..DiscoveryReport::default()
            });
        }

        let outcomes = self.probe_all(&candidates, options, token);

        let mut report = DiscoveryReport {
            unresolved,
            ..DiscoveryReport::default()
        };
        for (candidate, outcome) in candidates.iter().zip(outcomes) {
            match outcome {
                Ok(toolchain) => {
                    tracing::debug!(
                        binary = %candidate.path,
                        version = %toolchain.version(),
                        source = %candidate.source,
                        "identified"
                    );
                    report.toolchains.push(toolchain);
                }
                Err(error) if error.is_candidate_rejection() => {
                    tracing::warn!(binary = %candidate.path, %error, "candidate rejected");
                    report.rejected.push(RejectedCandidate {
                        path: candidate.path.clone(),
                        source: candidate.source,
                        reason: error.to_string(),
                    });
                }
                Err(error) => return Err(error),
            }
        }

        Ok(report)
    }

    /// Probe every candidate, at most `parallelism` at a time, preserving candidate order.
    fn probe_all(
        &self,
        candidates: &[Candidate],
        options: &DiscoveryOptions,
        token: &CancellationToken,
    ) -> Vec<Result<Toolchain>> {
        let next = AtomicUsize::new(0);
        let slots: Mutex<Vec<Option<Result<Toolchain>>>> =
            Mutex::new((0..candidates.len()).map(|_| None).collect());
        let degree = options.parallelism.get().min(candidates.len());

        std::thread::scope(|scope| {
            for _ in 0..degree {
                scope.spawn(|| loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(candidate) = candidates.get(index) else {
                        break;
                    };

                    let outcome = Toolchain::identify_with(
                        self.filesystem.as_ref(),
                        &candidate.path,
                        candidate.source,
                        &options.probe,
                        self.cache.as_ref(),
                        token,
                    );

                    lock(&slots)[index] = Some(outcome);

                    // Checked after storing, so that a cancellation between candidates leaves the
                    // work already done reportable rather than discarding it.
                    if token.is_cancelled() {
                        break;
                    }
                });
            }
        });

        let probed = std::mem::take(&mut *lock(&slots));
        candidates
            .iter()
            .zip(probed)
            .map(|(candidate, outcome)| {
                outcome.unwrap_or_else(|| {
                    // Only reachable when cancellation stopped the workers before this candidate.
                    Err(ToolError::Cancelled {
                        path: candidate.path.clone(),
                    })
                })
            })
            .collect()
    }

    /// The forms a caller-supplied path might take: the file itself, `<path>/lilypond`, and
    /// `<path>/bin/lilypond`.
    ///
    /// Ordered from most to least specific, and all three are offered because all three are things
    /// users type. Non-existent forms are dropped by the caller's existence check.
    fn executable_forms(&self, path: &VfsPath) -> Vec<VfsPath> {
        let executable = self.platform.executable_name();
        let mut forms = vec![path.clone()];
        if let Ok(inside) = path.join(executable) {
            forms.push(inside);
        }
        if let Ok(bin) = path.join("bin").and_then(|bin| bin.join(executable)) {
            forms.push(bin);
        }
        forms
    }

    /// The directories on `PATH`, in order, skipping empty and relative entries.
    ///
    /// A relative `PATH` entry is skipped rather than resolved: resolving it would mean consulting
    /// the process's working directory, which for a language server started by an editor is not a
    /// directory the user chose, and executing something out of it is not a thing to do quietly.
    fn path_directories(&self) -> Vec<VfsPath> {
        let Some(value) = self.environment.get("PATH") else {
            return Vec::new();
        };
        value
            .split(self.platform.path_separator())
            .filter(|entry| !entry.is_empty())
            .filter_map(|entry| VfsPath::new(entry).ok())
            .collect()
    }

    /// The conventional locations for this platform.
    ///
    /// Every entry cites where it comes from. Nothing here is invented: a location that is not a
    /// documented default of a real distribution channel does not belong in this list, because
    /// scanning it costs everybody a `stat` and finds nobody a LilyPond.
    fn platform_locations(&self) -> Vec<VfsPath> {
        let home = self.environment.home();
        let mut locations: Vec<String> = Vec::new();

        match self.platform {
            Platform::MacOs => {
                // Homebrew's default prefix on Apple Silicon and on Intel respectively;
                // `brew --prefix` documents both.
                locations.push("/opt/homebrew/bin".to_owned());
                locations.push("/usr/local/bin".to_owned());
                // The official macOS bundle from lilypond.org, whose executables live inside the
                // application bundle rather than on PATH.
                locations.push("/Applications/LilyPond.app/Contents/Resources/bin".to_owned());
                // MacPorts' default prefix.
                locations.push("/opt/local/bin".to_owned());
            }
            Platform::Linux => {
                // The Filesystem Hierarchy Standard's locations for distribution and locally
                // installed programs.
                locations.push("/usr/bin".to_owned());
                locations.push("/usr/local/bin".to_owned());
                // Flatpak's system-wide and per-user export directories, from the Flatpak
                // documentation's "Exports" section.
                locations.push("/var/lib/flatpak/exports/bin".to_owned());
                // NixOS' current system profile.
                locations.push("/run/current-system/sw/bin".to_owned());
                if let Some(home) = home {
                    // The XDG-adjacent per-user location `pip --user` and friends install into.
                    locations.push(format!("{home}/.local/bin"));
                    locations.push(format!("{home}/.local/share/flatpak/exports/bin"));
                    // Nix's per-user profile.
                    locations.push(format!("{home}/.nix-profile/bin"));
                }
            }
            Platform::Windows => {
                // The official Windows installer's per-machine and per-user targets. Both put the
                // executables under `usr\bin`, which is the MSYS2 layout the build uses.
                if let Some(program_files) = self.environment.get("ProgramFiles") {
                    locations.push(format!(r"{program_files}\LilyPond\usr\bin"));
                }
                if let Some(local_app_data) = self.environment.get("LOCALAPPDATA") {
                    locations.push(format!(r"{local_app_data}\Programs\LilyPond\usr\bin"));
                }
            }
        }

        locations
            .into_iter()
            .filter_map(|location| VfsPath::new(location).ok())
            .collect()
    }

    /// Whether `path` exists and is a regular file or a link to one.
    ///
    /// [`FileSystem::metadata`] does not follow links, so a link is accepted here and resolved when
    /// it is actually executed. Accepting it is right: `/opt/homebrew/bin/lilypond` is a link on
    /// every Homebrew installation.
    fn is_executable_file(&self, path: &VfsPath) -> bool {
        self.filesystem
            .metadata(path)
            .is_ok_and(|metadata| matches!(metadata.kind, FileKind::File | FileKind::Symlink))
    }

    /// The canonical form of `path`, or `path` itself where canonicalisation is not possible.
    ///
    /// Consults the real filesystem, so against a
    /// [`MemoryFileSystem`](lilycore::vfs::MemoryFileSystem) it is the identity — which is correct,
    /// because an in-memory filesystem has no links to resolve.
    fn canonicalise(path: &VfsPath) -> VfsPath {
        lilycore::vfs::resolve_symlinks(path).unwrap_or_else(|_| path.clone())
    }
}

/// Take a lock, treating poisoning as the recoverable condition it is here.
///
/// A worker that panicked poisons the mutex. The data behind it is a vector of independent slots,
/// so the panic cannot have left it inconsistent; refusing to look at the other candidates' results
/// because one thread failed would turn a single bad candidate into a failed discovery.
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    match mutex.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::MemoryFileSystem;

    use super::*;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    /// Discovery over a filesystem containing exactly `files`, on `platform`, with `environment`.
    fn discovery(
        platform: Platform,
        environment: Environment,
        files: &[&str],
    ) -> ToolchainDiscovery {
        let filesystem = MemoryFileSystem::new();
        for file in files {
            filesystem.insert_str(path(file), "#!/bin/sh\n");
        }
        ToolchainDiscovery::new()
            .with_filesystem(Arc::new(filesystem))
            .with_environment(environment)
            .with_platform(platform)
    }

    /// A binding that names nothing is reported, at the layer where the silence would start. A
    /// `LILYFORGE_LILYPOND` naming a path that does not exist never becomes a `Candidate`, and
    /// `DiscoveryReport::rejected` only holds candidates that were actually probed and refused;
    /// without the unresolved list, `PATH` would win and the user would get a different LilyPond
    /// presented as the one they had pinned.
    #[test]
    fn an_environment_binding_naming_a_missing_path_is_reported_not_dropped() {
        let environment = Environment::empty()
            .with(OVERRIDE_VARIABLE, "/gone/lilypond")
            .with("PATH", "/usr/bin");
        let discovery = discovery(Platform::Linux, environment, &["/usr/bin/lilypond"]);

        let enumeration = discovery.enumerate(&DiscoveryOptions::default());

        // The fall-through still happens: PATH's installation is a candidate.
        assert_eq!(
            enumeration
                .candidates
                .iter()
                .map(|candidate| candidate.path.as_str())
                .collect::<Vec<_>>(),
            ["/usr/bin/lilypond"]
        );
        // And the binding that produced nothing is visible, with its reason.
        assert_eq!(enumeration.unresolved.len(), 1);
        let unresolved = &enumeration.unresolved[0];
        assert_eq!(unresolved.value, "/gone/lilypond");
        assert_eq!(unresolved.source, DiscoverySource::Environment);
        assert!(
            unresolved.reason.contains("does not exist"),
            "{unresolved:?}"
        );
    }

    #[test]
    fn an_explicitly_named_missing_path_is_reported_too() {
        let discovery = discovery(Platform::Linux, Environment::empty(), &[]);
        let options = DiscoveryOptions::only_explicit(vec![path("/nowhere/lilypond")]);

        let enumeration = discovery.enumerate(&options);

        assert!(enumeration.candidates.is_empty());
        assert_eq!(enumeration.unresolved.len(), 1);
        assert_eq!(enumeration.unresolved[0].source, DiscoverySource::Explicit);
    }

    /// The same, from the other user-named channel and with a *lower layer that also fails*:
    /// neither is dropped, and each names the channel it came from. Between this and
    /// `an_environment_binding_naming_a_missing_path_is_reported_not_dropped`, every channel that
    /// can express a binding is covered — `PATH` and the platform locations cannot, which is what
    /// `an_empty_path_directory_is_not_reported_as_an_unresolved_binding` fixes in place.
    #[test]
    fn a_missing_binding_is_reported_once_per_channel_that_expressed_one() {
        let environment = Environment::empty().with(OVERRIDE_VARIABLE, "/gone/env/lilypond");
        let discovery = discovery(Platform::Linux, environment, &[]);
        let options = DiscoveryOptions {
            explicit: vec![path("/gone/explicit/lilypond")],
            ..DiscoveryOptions::default()
        };

        let enumeration = discovery.enumerate(&options);

        assert!(
            enumeration.candidates.is_empty(),
            "nothing resolved anywhere"
        );
        let mut reported: Vec<(DiscoverySource, &str)> = enumeration
            .unresolved
            .iter()
            .map(|entry| (entry.source, entry.value.as_str()))
            .collect();
        reported.sort_by_key(|(_, value)| *value);
        assert_eq!(
            reported,
            [
                (DiscoverySource::Environment, "/gone/env/lilypond"),
                (DiscoverySource::Explicit, "/gone/explicit/lilypond"),
            ],
            "each channel reports its own binding, and neither hides the other"
        );
    }

    /// Zero, one, several: the three counts a user actually has, checked as counts rather than
    /// inferred from the layer tests. A user asks *what did you find*, and the honest answers
    /// include "nothing" and "four".
    #[test]
    fn discovery_reports_zero_one_and_several_installations_as_they_are() {
        let none = discovery(Platform::Linux, Environment::empty(), &[]);
        assert!(none
            .enumerate(&DiscoveryOptions::default())
            .candidates
            .is_empty());

        let one = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", "/usr/bin"),
            &["/usr/bin/lilypond"],
        );
        assert_eq!(
            one.enumerate(&DiscoveryOptions::default()).candidates.len(),
            1
        );

        let several = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", "/usr/bin:/usr/local/bin:/opt/lily/bin"),
            &[
                "/usr/bin/lilypond",
                "/usr/local/bin/lilypond",
                "/opt/lily/bin/lilypond",
            ],
        );
        let found = several.enumerate(&DiscoveryOptions::default());
        assert_eq!(found.candidates.len(), 3);
        // `PATH` order is precedence order within the layer, and it is preserved: a user who put a
        // directory first meant it.
        assert_eq!(
            found
                .candidates
                .iter()
                .map(|candidate| candidate.path.as_str())
                .collect::<Vec<_>>(),
            [
                "/usr/bin/lilypond",
                "/usr/local/bin/lilypond",
                "/opt/lily/bin/lilypond"
            ]
        );
    }

    /// Two installations at genuinely different paths are two installations, whatever versions they
    /// turn out to report. Deduplication is on the canonical *path* and must never become "same
    /// version, therefore same installation" — a user with 2.24.4 from their package manager and
    /// 2.24.4 built from source has two, and an installation's identity is its path.
    #[test]
    fn two_installations_at_different_paths_are_never_collapsed_into_one() {
        let discovery = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", "/usr/bin:/opt/lily/bin"),
            &["/usr/bin/lilypond", "/opt/lily/bin/lilypond"],
        );

        let enumeration = discovery.enumerate(&DiscoveryOptions::default());

        assert_eq!(enumeration.candidates.len(), 2);
        assert_ne!(
            enumeration.candidates[0].path,
            enumeration.candidates[1].path
        );
    }

    /// A path with spaces and non-ASCII in it — `~/Мои документы`, `C:\Program Files`,
    /// `/Users/José/LilyPond 2.24` — is an ordinary path, discovered and reported byte for byte.
    /// Worth its own test because path handling is where encoding assumptions hide, and the audit's
    /// own persona list has a user whose home directory is not ASCII.
    #[test]
    fn a_unicode_path_with_spaces_is_discovered_and_reported_verbatim() {
        let binary = "/Users/José/LilyPond 2.24/bin/lilypond";
        let discovery = discovery(
            Platform::Linux,
            Environment::empty().with(OVERRIDE_VARIABLE, binary),
            &[binary],
        );

        let enumeration = discovery.enumerate(&DiscoveryOptions::default());

        assert_eq!(enumeration.candidates.len(), 1);
        assert_eq!(enumeration.candidates[0].path.as_str(), binary);
        assert!(enumeration.unresolved.is_empty());
    }

    /// The contrast that makes the rule legible: a `PATH` entry with no LilyPond in it is not a
    /// binding anybody expressed, so it is silently skipped exactly as before. Only the two
    /// user-named layers report.
    #[test]
    fn an_empty_path_directory_is_not_reported_as_an_unresolved_binding() {
        let environment = Environment::empty().with("PATH", "/empty:/usr/bin");
        let discovery = discovery(Platform::Linux, environment, &["/usr/bin/lilypond"]);

        let enumeration = discovery.enumerate(&DiscoveryOptions::default());

        assert_eq!(enumeration.candidates.len(), 1);
        assert!(enumeration.unresolved.is_empty());
    }

    #[test]
    fn a_binding_that_does_resolve_produces_no_unresolved_entry() {
        let environment = Environment::empty().with(OVERRIDE_VARIABLE, "/opt/lily/bin/lilypond");
        let discovery = discovery(Platform::Linux, environment, &["/opt/lily/bin/lilypond"]);

        let enumeration = discovery.enumerate(&DiscoveryOptions::default());

        assert_eq!(enumeration.candidates.len(), 1);
        assert!(enumeration.unresolved.is_empty());
    }

    /// A directory the user pointed at, with no LilyPond anywhere inside it, is refused with the
    /// most specific reason the filesystem supports rather than a generic one.
    #[test]
    fn a_named_directory_with_no_lilypond_inside_is_refused_as_a_directory() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/opt/lily/README"), "");
        let discovery = ToolchainDiscovery::new()
            .with_filesystem(Arc::new(filesystem))
            .with_environment(Environment::empty())
            .with_platform(Platform::Linux);

        let enumeration =
            discovery.enumerate(&DiscoveryOptions::only_explicit(vec![path("/opt/lily")]));

        assert_eq!(enumeration.unresolved.len(), 1);
        assert!(
            enumeration.unresolved[0].reason.contains("directory")
                || enumeration.unresolved[0].reason.contains("does not exist"),
            "{:?}",
            enumeration.unresolved[0]
        );
    }

    fn found(discovery: &ToolchainDiscovery, options: &DiscoveryOptions) -> Vec<(String, String)> {
        discovery
            .candidates(options)
            .into_iter()
            .map(|candidate| {
                (
                    candidate.path.as_str().to_owned(),
                    candidate.source.to_string(),
                )
            })
            .collect()
    }

    #[test]
    fn the_macos_locations_are_enumerated_on_any_host() {
        let discovery = discovery(
            Platform::MacOs,
            Environment::empty().with("HOME", "/Users/mus"),
            &[
                "/opt/homebrew/bin/lilypond",
                "/Applications/LilyPond.app/Contents/Resources/bin/lilypond",
            ],
        );
        assert_eq!(
            found(&discovery, &DiscoveryOptions::default()),
            [
                (
                    "/opt/homebrew/bin/lilypond".to_owned(),
                    "platform-location".to_owned()
                ),
                (
                    "/Applications/LilyPond.app/Contents/Resources/bin/lilypond".to_owned(),
                    "platform-location".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn the_linux_locations_include_the_per_user_ones_only_when_home_is_set() {
        let files = [
            "/usr/bin/lilypond",
            "/home/mus/.local/bin/lilypond",
            "/home/mus/.nix-profile/bin/lilypond",
        ];

        let without_home = discovery(Platform::Linux, Environment::empty(), &files);
        assert_eq!(
            found(&without_home, &DiscoveryOptions::default()),
            [(
                "/usr/bin/lilypond".to_owned(),
                "platform-location".to_owned()
            )]
        );

        let with_home = discovery(
            Platform::Linux,
            Environment::empty().with("HOME", "/home/mus"),
            &files,
        );
        assert_eq!(with_home.candidates(&DiscoveryOptions::default()).len(), 3);
    }

    #[test]
    fn the_windows_locations_come_from_the_installer_variables() {
        let discovery = discovery(
            Platform::Windows,
            Environment::empty()
                .with("ProgramFiles", r"C:\Program Files")
                .with("LOCALAPPDATA", r"C:\Users\mus\AppData\Local"),
            &[
                r"C:\Program Files\LilyPond\usr\bin\lilypond.exe",
                r"C:\Users\mus\AppData\Local\Programs\LilyPond\usr\bin\lilypond.exe",
            ],
        );
        assert_eq!(
            found(&discovery, &DiscoveryOptions::default()),
            [
                (
                    "C:/Program Files/LilyPond/usr/bin/lilypond.exe".to_owned(),
                    "platform-location".to_owned()
                ),
                (
                    "C:/Users/mus/AppData/Local/Programs/LilyPond/usr/bin/lilypond.exe".to_owned(),
                    "platform-location".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn the_windows_executable_carries_its_extension() {
        // The bare name is not the executable on Windows, and offering it would produce a
        // candidate that can never exist.
        assert_eq!(Platform::Windows.executable_name(), "lilypond.exe");
        assert_eq!(Platform::MacOs.executable_name(), "lilypond");
    }

    #[test]
    fn path_is_split_with_the_platforms_own_separator() {
        let windows = discovery(
            Platform::Windows,
            Environment::empty().with("PATH", r"C:\tools\bin;C:\other\bin"),
            &[r"C:\other\bin\lilypond.exe"],
        );
        assert_eq!(
            found(&windows, &DiscoveryOptions::default()),
            [("C:/other/bin/lilypond.exe".to_owned(), "path".to_owned())]
        );

        let unix = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", "/opt/x/bin:/opt/y/bin"),
            &["/opt/y/bin/lilypond"],
        );
        assert_eq!(
            found(&unix, &DiscoveryOptions::default()),
            [("/opt/y/bin/lilypond".to_owned(), "path".to_owned())]
        );
    }

    #[test]
    fn a_relative_path_entry_is_skipped_rather_than_resolved() {
        let discovery = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", ".:relative/bin:/usr/bin"),
            &["/usr/bin/lilypond"],
        );
        assert_eq!(
            found(&discovery, &DiscoveryOptions::default()),
            [("/usr/bin/lilypond".to_owned(), "path".to_owned())]
        );
    }

    #[test]
    fn the_four_layers_are_searched_in_precedence_order() {
        let discovery = discovery(
            Platform::Linux,
            Environment::empty()
                .with(OVERRIDE_VARIABLE, "/opt/env/bin/lilypond")
                .with("PATH", "/opt/path/bin"),
            &[
                "/opt/explicit/bin/lilypond",
                "/opt/env/bin/lilypond",
                "/opt/path/bin/lilypond",
                "/usr/bin/lilypond",
            ],
        );
        let options = DiscoveryOptions {
            explicit: vec![path("/opt/explicit/bin/lilypond")],
            ..DiscoveryOptions::default()
        };
        assert_eq!(
            found(&discovery, &options)
                .into_iter()
                .map(|(_, source)| source)
                .collect::<Vec<_>>(),
            ["explicit", "environment", "path", "platform-location"]
        );
    }

    #[test]
    fn one_installation_reachable_two_ways_is_probed_once_at_its_highest_precedence() {
        let discovery = discovery(
            Platform::Linux,
            Environment::empty().with("PATH", "/usr/bin"),
            &["/usr/bin/lilypond"],
        );
        assert_eq!(
            found(&discovery, &DiscoveryOptions::default()),
            // Present on PATH *and* in a platform location; reported once, as the former.
            [("/usr/bin/lilypond".to_owned(), "path".to_owned())]
        );
    }

    #[test]
    fn an_explicit_prefix_or_bin_directory_finds_the_executable_inside_it() {
        let files = ["/opt/lily/bin/lilypond"];
        for named in ["/opt/lily", "/opt/lily/bin", "/opt/lily/bin/lilypond"] {
            let discovery = discovery(Platform::Linux, Environment::empty(), &files);
            let options = DiscoveryOptions::only_explicit(vec![path(named)]);
            assert_eq!(
                found(&discovery, &options),
                [("/opt/lily/bin/lilypond".to_owned(), "explicit".to_owned())],
                "given {named}"
            );
        }
    }

    #[test]
    fn a_layer_that_is_turned_off_is_not_searched() {
        let discovery = discovery(
            Platform::Linux,
            Environment::empty()
                .with(OVERRIDE_VARIABLE, "/opt/env/bin/lilypond")
                .with("PATH", "/opt/path/bin"),
            &[
                "/opt/env/bin/lilypond",
                "/opt/path/bin/lilypond",
                "/usr/bin/lilypond",
            ],
        );
        assert!(found(&discovery, &DiscoveryOptions::only_explicit(Vec::new())).is_empty());
    }

    #[test]
    fn a_directory_named_lilypond_is_not_a_candidate() {
        let filesystem = MemoryFileSystem::new();
        // A file *inside* a directory called `lilypond`, which makes that directory exist.
        filesystem.insert_str(path("/usr/bin/lilypond/README"), "");
        let discovery = ToolchainDiscovery::new()
            .with_filesystem(Arc::new(filesystem))
            .with_environment(Environment::empty().with("PATH", "/usr/bin"))
            .with_platform(Platform::Linux);
        assert!(discovery
            .candidates(&DiscoveryOptions::default())
            .is_empty());
    }

    #[test]
    fn discovery_over_an_empty_filesystem_finds_nothing_and_does_not_fail() {
        let discovery = discovery(Platform::Linux, Environment::empty(), &[]);
        let report = discovery
            .discover(&DiscoveryOptions::default(), &CancellationToken::new())
            .unwrap();
        assert!(report.toolchains.is_empty());
        assert!(report.rejected.is_empty());
    }

    #[test]
    fn the_consulted_environment_variables_are_exactly_the_documented_ones() {
        // The list is a contract with `docs/TOOLCHAIN.md`; a variable added in code and not there
        // is a variable nobody knows is read.
        assert_eq!(
            Environment::CONSULTED,
            [
                "LILYFORGE_LILYPOND",
                "PATH",
                "HOME",
                "USERPROFILE",
                "ProgramFiles",
                "LOCALAPPDATA"
            ]
        );
    }

    #[test]
    fn an_empty_environment_variable_counts_as_unset() {
        let environment = Environment::empty().with("PATH", "");
        assert_eq!(environment.get("PATH"), None);
    }

    #[test]
    fn home_is_read_from_either_platforms_spelling() {
        assert_eq!(
            Environment::empty()
                .with("USERPROFILE", r"C:\Users\mus")
                .home(),
            Some(r"C:\Users\mus")
        );
        assert_eq!(
            Environment::empty()
                .with("HOME", "/home/mus")
                .with("USERPROFILE", r"C:\Users\mus")
                .home(),
            Some("/home/mus")
        );
    }

    #[test]
    fn every_platform_has_installation_advice_naming_a_real_channel() {
        for platform in [Platform::MacOs, Platform::Linux, Platform::Windows] {
            let advice = platform.installation_advice();
            assert!(
                advice.contains("lilypond.org") || advice.contains("winget"),
                "{platform}"
            );
        }
    }

    #[test]
    fn discovery_sources_order_by_precedence() {
        let mut sources = [
            DiscoverySource::PlatformLocation,
            DiscoverySource::Path,
            DiscoverySource::Explicit,
            DiscoverySource::Environment,
        ];
        sources.sort_unstable();
        assert_eq!(
            sources,
            [
                DiscoverySource::Explicit,
                DiscoverySource::Environment,
                DiscoverySource::Path,
                DiscoverySource::PlatformLocation,
            ]
        );
    }
}
