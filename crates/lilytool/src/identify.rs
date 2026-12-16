// SPDX-License-Identifier: MIT OR Apache-2.0

//! Establishing what a particular LilyPond binary is.
//!
//! # Two channels, and why one is preferred
//!
//! LilyPond will tell you its version two ways, and they are not equally trustworthy.
//!
//! **The Scheme channel.** `lilypond -e '(display (ly:version))'` prints `(2 26 0)`. It is a Scheme
//! datum produced by the program's own accessor. It is not translated, not reformatted between
//! releases, and not decorated. The same invocation yields `(ly:get-option 'datadir)` and Guile's
//! own `(version)`, so **one process gives the version, the data tree and the exact Guile version**
//! — `3.0.11`, where the human banner says only `3.0`.
//!
//! **The human channel.** `lilypond --version` prints `GNU LilyPond 2.26.0 (running Guile 3.0)` —
//! or, on an Italian machine, `GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)`. The numbers survive
//! translation; the words around them do not. Parsing it is possible but it is parsing prose.
//!
//! So the Scheme channel is tried first and the human one is the fallback, and which was used is
//! recorded on the result as [`IdentificationChannel`] — because a support report that says "we
//! read this from the translated banner" is a different report from one that says "we asked the
//! program".
//!
//! # One invocation, not three
//!
//! `lilypond -dhelp -e '<probe>'` runs the probe expression **and** prints the `ly:set-option`
//! listing, in that order, exiting `0`. Verified on 2.24.4 and 2.26.0. So identification costs two
//! spawns rather than the five a naive implementation would take (version, data tree, Guile
//! version, options, formats): this one, and `--help` for the format list. The probe's output is
//! delimited by sentinels so that its position within the combined output is irrelevant.
//!
//! # Paths LilyPond reports
//!
//! Verified on macOS 14.8, LilyPond 2.26.0:
//!
//! - An **absolute** input path is echoed back verbatim. Symbolic links are **not** resolved:
//!   `/tmp/x.ly` is reported as `/tmp/x.ly`, even though `/tmp` is a link to `/private/tmp`.
//! - A **relative** input path is resolved against the process's *canonical* working directory, so
//!   the same file compiled as `x.ly` from `/tmp` is reported as `/private/tmp/x.ly`.
//! - The data tree in `(ly:get-option 'datadir)` is the real, link-resolved path even when the
//!   binary was reached through a link: `/opt/homebrew/bin/lilypond` reports
//!   `/opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0`.
//!
//! **Any component mapping LilyPond's output back to a [`FileId`](lilycore::id::FileId) must
//! therefore canonicalise both sides**, because the same file can arrive spelled two ways within
//! one build. `lilybuild` owns that mapping and depends on knowing it.

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileSystem, VfsPath};

use crate::cache::{BinaryFingerprint, CapabilityCache};
use crate::capability::Capabilities;
use crate::discovery::DiscoverySource;
use crate::error::{DatadirProblem, ProbeProblem, Result, ToolError};
use crate::exec::{self, ProbeOptions};

/// The sentinel opening the probe's output.
const PROBE_BEGIN: &str = "LILYFORGE-PROBE-BEGIN";
/// The sentinel closing it.
const PROBE_END: &str = "LILYFORGE-PROBE-END";

/// The Scheme expression the probe evaluates.
///
/// Four lines between two sentinels: the LilyPond version, the data tree, the Guile version. It
/// does **not** call `(exit)`, because exiting would pre-empt the `-dhelp` listing that shares the
/// invocation.
///
/// `(quote datadir)` rather than `'datadir` so that the expression survives every layer of shell
/// and argument quoting between here and the child. Arguments are passed as a vector and no shell
/// is involved, but this expression also appears verbatim in `docs/TOOLCHAIN.md` for a user to
/// paste, and the quoted form is the one that works there too.
const PROBE_EXPRESSION: &str = concat!(
    "(begin ",
    "(display \"LILYFORGE-PROBE-BEGIN\") (newline) ",
    "(display (ly:version)) (newline) ",
    "(display (ly:get-option (quote datadir))) (newline) ",
    "(display (version)) (newline) ",
    "(display \"LILYFORGE-PROBE-END\") (newline))",
);

/// The companion programs LilyPond installs beside itself.
///
/// Detected by looking for the file, never by running it: `convert-ly` in particular is driven by
/// `lilybuild`, and executing it here to ask its version would double the cost of discovery for
/// information nothing yet needs.
pub const COMPANION_NAMES: [&str; 4] = ["convert-ly", "musicxml2ly", "abc2ly", "lilypond-book"];

/// The subdirectory of the data tree holding Scheme modules.
pub const SCM_SUBDIRECTORY: &str = "scm";
/// The subdirectory of the data tree holding LilyPond initialisation files.
pub const LY_SUBDIRECTORY: &str = "ly";

/// A three-part LilyPond version.
///
/// Ordered as a version, not as text: the derived ordering compares the fields in declaration
/// order, so `2.24.0 < 2.26.0 < 2.100.0` — which a lexicographic comparison of `"2.100.0"` and
/// `"2.26.0"` gets wrong, and which LilyPond will eventually make matter.
///
/// # Examples
///
/// ```
/// use lilytool::LilyPondVersion;
///
/// let stable: LilyPondVersion = "2.26.0".parse()?;
/// assert_eq!(stable, LilyPondVersion::new(2, 26, 0));
/// assert!(LilyPondVersion::new(2, 24, 0) < stable);
/// assert!(stable < LilyPondVersion::new(2, 100, 0));
///
/// // A two-part version is a version with patch zero, which is how `\version "2.24"` reads.
/// assert_eq!("2.24".parse::<LilyPondVersion>()?, LilyPondVersion::new(2, 24, 0));
///
/// // The Scheme channel's own spelling.
/// assert_eq!(LilyPondVersion::from_scheme_list("(2 26 0)"), Some(stable));
/// # Ok::<_, lilytool::VersionParseError>(())
/// ```
/// # Serialised form
///
/// A **string**, `"2.26.0"`, not a three-field object. The type is serialised into the capability
/// cache, into the CLI's `--json` output and out of the fixture manifest's `min_lilypond` key, and
/// in all three a version is something a person reads and writes. `VfsPath` takes the same approach
/// for the same reason.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(into = "String", try_from = "String")]
pub struct LilyPondVersion {
    /// The major version. `2` for every release this ecosystem has met.
    pub major: u16,
    /// The minor version. Even in a stable release, odd in a development one.
    pub minor: u16,
    /// The patch version.
    pub patch: u16,
}

impl From<LilyPondVersion> for String {
    fn from(version: LilyPondVersion) -> Self {
        version.to_string()
    }
}

impl TryFrom<String> for LilyPondVersion {
    type Error = VersionParseError;

    fn try_from(text: String) -> std::result::Result<Self, Self::Error> {
        text.parse()
    }
}

impl LilyPondVersion {
    /// A version from its three parts.
    #[must_use]
    pub const fn new(major: u16, minor: u16, patch: u16) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Whether this is a development release, by LilyPond's own convention that an odd minor
    /// number is unstable.
    #[must_use]
    pub const fn is_development(self) -> bool {
        self.minor % 2 == 1
    }

    /// Parse the Scheme list `(ly:version)` returns, such as `(2 26 0)`.
    ///
    /// Returns `None` for anything that is not exactly three integers in parentheses. Tolerant of
    /// surrounding whitespace and of nothing else: this is the channel that is supposed to be
    /// exact, and accepting a near miss here would hide a change in LilyPond's own output.
    #[must_use]
    pub fn from_scheme_list(text: &str) -> Option<Self> {
        let inner = text.trim().strip_prefix('(')?.strip_suffix(')')?;
        let mut parts = inner.split_whitespace();
        let version = Self {
            major: parts.next()?.parse().ok()?,
            minor: parts.next()?.parse().ok()?,
            patch: parts.next()?.parse().ok()?,
        };
        parts.next().is_none().then_some(version)
    }

    /// Parse the banner `lilypond --version` prints.
    ///
    /// Locale-independent by construction: it looks for the token `LilyPond`, which is a proper
    /// noun and is not translated, and takes the version from the token after it. Verified against
    /// both `GNU LilyPond 2.26.0 (running Guile 3.0)` and
    /// `GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)`.
    #[must_use]
    pub fn from_version_banner(text: &str) -> Option<Self> {
        let mut tokens = text.split_whitespace();
        while let Some(token) = tokens.next() {
            if token == "LilyPond" {
                if let Some(version) = tokens.next().and_then(|next| next.parse().ok()) {
                    return Some(version);
                }
            }
        }
        None
    }
}

impl std::fmt::Display for LilyPondVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Why a string is not a LilyPond version.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{text}` is not a LilyPond version: expected `MAJOR.MINOR` or `MAJOR.MINOR.PATCH`")]
pub struct VersionParseError {
    /// The string as supplied.
    pub text: String,
}

impl std::str::FromStr for LilyPondVersion {
    type Err = VersionParseError;

    /// Parse `2.26.0`, or `2.26` as `2.26.0`.
    ///
    /// Two parts are accepted because that is how a `\version` statement and a project manifest
    /// most often spell a requirement, and `lilybuild` resolves those against this type.
    fn from_str(text: &str) -> std::result::Result<Self, Self::Err> {
        fn parse(text: &str) -> Option<LilyPondVersion> {
            let mut parts = text.trim().split('.');
            let major = parts.next()?.parse().ok()?;
            let minor = parts.next()?.parse().ok()?;
            let patch = match parts.next() {
                Some(patch) => patch.parse().ok()?,
                None => 0,
            };
            parts.next().is_none().then_some(LilyPondVersion {
                major,
                minor,
                patch,
            })
        }

        parse(text).ok_or_else(|| VersionParseError {
            text: text.to_owned(),
        })
    }
}

/// Which channel supplied an installation's facts.
///
/// Carried on every [`Toolchain`] so that a support report can say how its data was obtained. When
/// this reads [`IdentificationChannel::VersionOutput`], the numbers came from parsing a translated
/// banner and the Guile version is the coarse one the banner prints.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum IdentificationChannel {
    /// `-e '(display (ly:version))'` and its companions. The preferred channel.
    Scheme,
    /// `--version`, parsed. The fallback.
    VersionOutput,
}

impl std::fmt::Display for IdentificationChannel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Scheme => "the Scheme interface",
            Self::VersionOutput => "the --version banner",
        })
    }
}

/// The companion programs found beside a LilyPond binary.
///
/// Every field is `Option` because every one of them is genuinely optional: a minimal distribution
/// package may ship none of them, and a Python-less installation ships neither `musicxml2ly` nor
/// `abc2ly`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Companions {
    /// `convert-ly`, which upgrades a source file between LilyPond versions. Driven by `lilybuild`;
    /// only located here.
    pub convert_ly: Option<VfsPath>,
    /// `musicxml2ly`.
    pub musicxml2ly: Option<VfsPath>,
    /// `abc2ly`.
    pub abc2ly: Option<VfsPath>,
    /// `lilypond-book`.
    pub lilypond_book: Option<VfsPath>,
}

impl Companions {
    /// Every companion that was found, as `(name, path)` pairs in [`COMPANION_NAMES`] order.
    #[must_use]
    pub fn present(&self) -> Vec<(&'static str, &VfsPath)> {
        [
            ("convert-ly", self.convert_ly.as_ref()),
            ("musicxml2ly", self.musicxml2ly.as_ref()),
            ("abc2ly", self.abc2ly.as_ref()),
            ("lilypond-book", self.lilypond_book.as_ref()),
        ]
        .into_iter()
        .filter_map(|(name, path)| path.map(|path| (name, path)))
        .collect()
    }

    /// Every companion that was looked for and not found, in [`COMPANION_NAMES`] order.
    #[must_use]
    pub fn missing(&self) -> Vec<&'static str> {
        [
            ("convert-ly", self.convert_ly.is_some()),
            ("musicxml2ly", self.musicxml2ly.is_some()),
            ("abc2ly", self.abc2ly.is_some()),
            ("lilypond-book", self.lilypond_book.is_some()),
        ]
        .into_iter()
        .filter_map(|(name, found)| (!found).then_some(name))
        .collect()
    }
}

/// Everything a probe establishes about an installation, and the whole of what the cache stores.
///
/// Separate from [`Toolchain`] because these are the facts that depend only on the binary — so they
/// are exactly the facts a fingerprint can key. Which precedence layer found the binary, and which
/// companions sit beside it, are context and cheap to recompute, so they are not stored.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProbedFacts {
    /// The LilyPond version.
    pub version: LilyPondVersion,
    /// The Guile version, as the probe reported it: `3.0.11` from the Scheme channel, `3.0` from
    /// the banner, `None` if neither said.
    pub guile_version: Option<String>,
    /// The data tree, as a string so that the cache document does not depend on `lilycore`'s
    /// `serde` feature.
    pub datadir: String,
    /// Which channel these came from.
    pub identified_via: IdentificationChannel,
    /// What the installation supports.
    pub capabilities: Capabilities,
}

/// One LilyPond installation, fully identified.
///
/// A value type: cloneable, comparable, and serialisable behind the `serde` feature, because the
/// CLI's `--json` output and `lilybridge`'s DTOs both project it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Toolchain {
    binary: VfsPath,
    version: LilyPondVersion,
    guile_version: Option<String>,
    datadir: VfsPath,
    scm_dir: VfsPath,
    ly_dir: VfsPath,
    companions: Companions,
    capabilities: Capabilities,
    discovered_via: DiscoverySource,
    identified_via: IdentificationChannel,
}

impl Toolchain {
    /// Identify the installation at `binary`.
    ///
    /// Two process spawns against the real filesystem, no cache. **Blocks** for as long as they
    /// take, bounded by `options.timeout` per spawn (contract AC-5). Cancellation is checked before
    /// each spawn and within each one, and kills the child (contract AC-3).
    ///
    /// The result records [`DiscoverySource::Explicit`], because a caller naming a path *is* the
    /// explicit precedence layer. [`ToolchainRegistry`](crate::ToolchainRegistry) records the layer
    /// that actually found each installation.
    ///
    /// # Errors
    ///
    /// - [`ToolError::Refused`] if `binary` is not a regular file.
    /// - [`ToolError::NotLilyPond`] if it runs but is something else.
    /// - [`ToolError::UnsupportedVersion`] if it is LilyPond older than
    ///   `options.minimum_version`.
    /// - [`ToolError::DatadirInvalid`] if the data tree it reports is missing or has no `scm` or
    ///   `ly` subdirectory.
    /// - [`ToolError::Timeout`], [`ToolError::Cancelled`], [`ToolError::Spawn`],
    ///   [`ToolError::Probe`] as their documentation describes.
    pub fn identify(
        binary: &VfsPath,
        options: &ProbeOptions,
        token: &CancellationToken,
    ) -> Result<Self> {
        Self::identify_with(
            &lilycore::vfs::OsFileSystem,
            binary,
            DiscoverySource::Explicit,
            options,
            None,
            token,
        )
    }

    /// Identify `binary`, consulting `cache` first and populating it on a miss.
    ///
    /// The registry's entry point. Separate from [`Toolchain::identify`] because a cache is a
    /// property of an application's state, not of a binary, and threading one through the public
    /// single-shot call would make the simple case carry the complicated one's parameters.
    pub(crate) fn identify_with(
        filesystem: &dyn FileSystem,
        binary: &VfsPath,
        source: DiscoverySource,
        options: &ProbeOptions,
        cache: Option<&CapabilityCache>,
        token: &CancellationToken,
    ) -> Result<Self> {
        Self::cancelled_if_asked(binary, token)?;

        let fingerprint = BinaryFingerprint::of(filesystem, binary)?;
        let facts = if let Some(facts) = cache.and_then(|cache| cache.get(&fingerprint)) {
            facts
        } else {
            let facts = Self::probe(binary, options, &fingerprint, token)?;
            if let Some(cache) = cache {
                // A cache that cannot be written costs speed, never correctness.
                if let Err(error) = cache.put(&facts) {
                    tracing::warn!(binary = %binary, %error, "cannot store the capability probe");
                }
            }
            facts
        };

        if facts.version < options.minimum_version {
            return Err(ToolError::UnsupportedVersion {
                path: binary.clone(),
                found: facts.version,
                minimum: options.minimum_version,
            });
        }

        let (datadir, scm_dir, ly_dir) = validate_datadir(filesystem, binary, &facts.datadir)?;

        Ok(Self {
            binary: binary.clone(),
            version: facts.version,
            guile_version: facts.guile_version,
            datadir,
            scm_dir,
            ly_dir,
            companions: companions_beside(filesystem, binary),
            capabilities: facts.capabilities,
            discovered_via: source,
            identified_via: facts.identified_via,
        })
    }

    /// The two spawns.
    fn probe(
        binary: &VfsPath,
        options: &ProbeOptions,
        fingerprint: &BinaryFingerprint,
        token: &CancellationToken,
    ) -> Result<ProbedFacts> {
        let combined = exec::run(binary, &["-dhelp", "-e", PROBE_EXPRESSION], options, token)?;
        let text = combined.text();

        let capabilities = Capabilities::from_probe_output(text, None).map_err(|_| {
            // Nothing that answers `-dhelp` with something other than an option listing is
            // LilyPond, so this is a rejection rather than a parse failure.
            ToolError::NotLilyPond {
                path: binary.clone(),
                found: combined.abbreviated(),
            }
        })?;

        Self::cancelled_if_asked(binary, token)?;
        let help = exec::run(binary, &["--help"], options, token)?;
        let capabilities = Capabilities::from_probe_output(text, Some(help.text()))
            .unwrap_or(capabilities)
            .probed_from(fingerprint.clone());

        if let Some(block) = scheme_block(text) {
            Self::facts_from_scheme(binary, &block, capabilities)
        } else {
            tracing::debug!(
                binary = %binary,
                "the Scheme channel produced no answer; falling back to the --version banner"
            );
            Self::facts_from_banner(binary, options, capabilities, token)
        }
    }

    fn facts_from_scheme(
        binary: &VfsPath,
        block: &SchemeBlock,
        capabilities: Capabilities,
    ) -> Result<ProbedFacts> {
        let version = LilyPondVersion::from_scheme_list(&block.version).ok_or_else(|| {
            // `ly:version` answered with something that is not a version: LilyPond changed its
            // output, or this is not LilyPond wearing a convincing disguise.
            ToolError::Probe {
                path: binary.clone(),
                reason: ProbeProblem::UnreadableVersion,
            }
        })?;

        if block.datadir.trim().is_empty() {
            return Err(ToolError::Probe {
                path: binary.clone(),
                reason: ProbeProblem::MissingDatadir,
            });
        }

        Ok(ProbedFacts {
            version,
            guile_version: non_empty(&block.guile_version),
            datadir: block.datadir.trim().to_owned(),
            identified_via: IdentificationChannel::Scheme,
            capabilities,
        })
    }

    /// The fallback: `--version` for the numbers, and the `datadir` option's own default for the
    /// data tree.
    ///
    /// The data tree does not need a third spawn even here, because `-dhelp` prints
    /// `datadir ("/…")` among its defaults and that listing has already been captured. It is a
    /// quoted Scheme string, so the quotation marks come off.
    fn facts_from_banner(
        binary: &VfsPath,
        options: &ProbeOptions,
        capabilities: Capabilities,
        token: &CancellationToken,
    ) -> Result<ProbedFacts> {
        let banner = exec::run(binary, &["--version"], options, token)?;
        let text = banner.text();

        let version =
            LilyPondVersion::from_version_banner(text).ok_or_else(|| ToolError::NotLilyPond {
                path: binary.clone(),
                found: banner.abbreviated(),
            })?;

        let datadir = capabilities
            .option_default("datadir")
            .map(unquote_scheme_string)
            .filter(|datadir| !datadir.trim().is_empty())
            .ok_or_else(|| ToolError::Probe {
                path: binary.clone(),
                reason: ProbeProblem::MissingDatadir,
            })?;

        Ok(ProbedFacts {
            version,
            guile_version: guile_version_from_banner(text),
            datadir,
            identified_via: IdentificationChannel::VersionOutput,
            capabilities,
        })
    }

    fn cancelled_if_asked(binary: &VfsPath, token: &CancellationToken) -> Result<()> {
        token.check().map_err(|_| ToolError::Cancelled {
            path: binary.clone(),
        })
    }

    /// The binary, canonicalised.
    #[must_use]
    pub const fn binary(&self) -> &VfsPath {
        &self.binary
    }

    /// The LilyPond version.
    #[must_use]
    pub const fn version(&self) -> LilyPondVersion {
        self.version
    }

    /// The Guile version, as reported.
    #[must_use]
    pub fn guile_version(&self) -> Option<&str> {
        self.guile_version.as_deref()
    }

    /// The data tree, verified to exist and to contain `scm` and `ly`.
    #[must_use]
    pub const fn datadir(&self) -> &VfsPath {
        &self.datadir
    }

    /// `datadir/scm`, where `groblens`'s probe finds the modules it is written against.
    #[must_use]
    pub fn scm_dir(&self) -> VfsPath {
        self.scm_dir.clone()
    }

    /// `datadir/ly`, where `lilyparse`'s builtin extraction finds the initialisation files it reads
    /// contexts from.
    #[must_use]
    pub fn ly_dir(&self) -> VfsPath {
        self.ly_dir.clone()
    }

    /// The companion programs found beside the binary.
    #[must_use]
    pub const fn companions(&self) -> &Companions {
        &self.companions
    }

    /// What this installation supports.
    #[must_use]
    pub const fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    /// Which precedence layer found it.
    #[must_use]
    pub const fn discovered_via(&self) -> DiscoverySource {
        self.discovered_via
    }

    /// Which channel its facts came from.
    #[must_use]
    pub const fn identified_via(&self) -> IdentificationChannel {
        self.identified_via
    }

    /// A toolchain assembled without probing anything, for tests.
    ///
    /// Confined to `cfg(test)` and to this crate. Resolving a
    /// [`VersionRequirement`](crate::VersionRequirement) against a synthetic registry has to be
    /// possible on a CI runner with no LilyPond installed. Exposing it more widely would make it
    /// possible to hand the rest of the ecosystem a `Toolchain` that describes nothing — which
    /// `docs/CONVENTIONS.md` §8 calls the most damaging thing on its list, because it passes
    /// review.
    ///
    /// The `expect`s below are the test carve-out of `docs/CONVENTIONS.md` §10.2 — this function is
    /// `cfg(test)`, so it is exactly the code that is not shipped — applied at the narrowest scope
    /// the attribute reaches, because the function sits outside the `mod tests` that would
    /// otherwise carry it.
    #[cfg(test)]
    #[allow(clippy::expect_used)]
    pub(crate) fn synthetic(
        binary: &str,
        version: LilyPondVersion,
        source: DiscoverySource,
    ) -> Self {
        let binary = VfsPath::new(binary).expect("the test path is absolute");
        let datadir = VfsPath::new("/synthetic/share/lilypond").expect("absolute");
        Self {
            binary,
            version,
            guile_version: None,
            scm_dir: datadir.join(SCM_SUBDIRECTORY).expect("a valid join"),
            ly_dir: datadir.join(LY_SUBDIRECTORY).expect("a valid join"),
            datadir,
            companions: Companions::default(),
            capabilities: Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            discovered_via: source,
            identified_via: IdentificationChannel::Scheme,
        }
    }

    /// Build a `Toolchain` value directly from its parts, without probing or reading the
    /// filesystem at all.
    ///
    /// For `lilybuild`'s own test suite, which needs a `Toolchain` to validate a command line
    /// against without spawning a real LilyPond or depending on this crate's `cfg(test)`-only
    /// `Toolchain::synthetic` — which is confined to this crate and cannot be reached from
    /// `lilybuild`. Recorded in this crate's `CHANGELOG.md` rather than duplicated as a private
    /// copy in `lilybuild`.
    ///
    /// Unlike [`Toolchain::identify`], nothing here is checked against reality: the caller is
    /// asserting these facts are true, not discovering them. A value built this way should never
    /// reach anything that treats it as the result of a real probe.
    #[must_use]
    pub fn from_parts(
        binary: VfsPath,
        version: LilyPondVersion,
        datadir: VfsPath,
        capabilities: Capabilities,
        discovered_via: DiscoverySource,
    ) -> Self {
        let scm_dir = datadir
            .join(SCM_SUBDIRECTORY)
            .unwrap_or_else(|_| datadir.clone());
        let ly_dir = datadir
            .join(LY_SUBDIRECTORY)
            .unwrap_or_else(|_| datadir.clone());
        Self {
            binary,
            version,
            guile_version: None,
            scm_dir,
            ly_dir,
            datadir,
            companions: Companions::default(),
            capabilities,
            discovered_via,
            identified_via: IdentificationChannel::Scheme,
        }
    }
}

/// The three lines the probe expression prints, once the sentinels have been found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SchemeBlock {
    version: String,
    datadir: String,
    guile_version: String,
}

/// Extract the probe's output from whatever else shared the invocation.
///
/// The sentinels make this independent of where the block lands: LilyPond 2.24 and 2.26 print
/// `-e` output before the `-dhelp` listing, and nothing in this crate depends on that staying true.
fn scheme_block(text: &str) -> Option<SchemeBlock> {
    let after_begin = text.split_once(PROBE_BEGIN)?.1;
    let inner = after_begin.split_once(PROBE_END)?.0;

    let mut lines = inner.lines().map(str::trim).filter(|line| !line.is_empty());
    Some(SchemeBlock {
        version: lines.next()?.to_owned(),
        datadir: lines.next()?.to_owned(),
        // Guile's own `(version)`. Absent rather than fatal if a future release stops answering.
        guile_version: lines.next().unwrap_or_default().to_owned(),
    })
}

/// The Guile version out of a `--version` banner.
///
/// Looks for the token `Guile`, which like `LilyPond` is a proper noun the translations keep, and
/// takes what follows it. Handles both `(running Guile 3.0)` and `(in esecuzione Guile 3.0)`.
fn guile_version_from_banner(text: &str) -> Option<String> {
    let mut tokens = text.split_whitespace();
    while let Some(token) = tokens.next() {
        if token == "Guile" {
            let next = tokens.next()?.trim_end_matches([')', '.', ',']);
            return non_empty(next);
        }
    }
    None
}

/// Strip the quotation marks from a Scheme string datum, leaving anything else alone.
fn unquote_scheme_string(datum: &str) -> String {
    datum
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(datum)
        .to_owned()
}

fn non_empty(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// Check the reported data tree and derive its two load-bearing subdirectories.
///
/// `scm` and `ly` are checked by name because they are what the ecosystem needs: `lilyparse`'s
/// builtin database is extracted from `scm/lily/define-grobs.scm`, and `groblens` writes its probe
/// against the modules beside it. A data tree without them is not usable, and saying so here is
/// better than a confusing failure three phases later.
fn validate_datadir(
    filesystem: &dyn FileSystem,
    binary: &VfsPath,
    reported: &str,
) -> Result<(VfsPath, VfsPath, VfsPath)> {
    let datadir = VfsPath::new(reported).map_err(|_| ToolError::DatadirInvalid {
        path: binary.clone(),
        datadir: camino::Utf8PathBuf::from(reported),
        reason: DatadirProblem::NotAbsolute,
    })?;

    let problem = |reason| ToolError::DatadirInvalid {
        path: binary.clone(),
        datadir: datadir.as_utf8_path().to_owned(),
        reason,
    };

    if !filesystem.exists(&datadir) {
        return Err(problem(DatadirProblem::Missing));
    }

    let scm_dir = datadir.join(SCM_SUBDIRECTORY)?;
    if !filesystem.exists(&scm_dir) {
        return Err(problem(DatadirProblem::NoScmDirectory));
    }

    let ly_dir = datadir.join(LY_SUBDIRECTORY)?;
    if !filesystem.exists(&ly_dir) {
        return Err(problem(DatadirProblem::NoLyDirectory));
    }

    Ok((datadir, scm_dir, ly_dir))
}

/// Look for the companion programs in the binary's own directory.
///
/// Three spellings are tried for each: the bare name, the name with the platform's executable
/// extension, and the name with `.py`. LilyPond's own distributions differ — the macOS and Linux
/// builds ship `convert-ly` as an extensionless script, while the Windows build ships
/// `convert-ly.py` and *no* executable wrapper (checked against `lilypond-2.26.0-mingw-x86_64.zip`:
/// its `bin/` holds `lilypond.exe`, but every companion is a bare `.py`). The `.exe` spelling is
/// still tried, since it costs one `stat` against a directory that is already warm and a future
/// package may reinstate it. A `.py` result is not directly spawnable on Windows; running it is
/// `lilybuild::version::convert_ly_command`'s problem, and it solves it with the `python.exe` the
/// same package bundles beside these scripts.
fn companions_beside(filesystem: &dyn FileSystem, binary: &VfsPath) -> Companions {
    let Some(directory) = binary.parent() else {
        return Companions::default();
    };

    let mut found = [None, None, None, None];
    for (slot, name) in found.iter_mut().zip(COMPANION_NAMES) {
        *slot = [
            name.to_owned(),
            format!("{name}{}", std::env::consts::EXE_SUFFIX),
            format!("{name}.py"),
        ]
        .into_iter()
        .filter_map(|candidate| directory.join(candidate).ok())
        .find(|candidate| filesystem.exists(candidate));
    }

    let [convert_ly, musicxml2ly, abc2ly, lilypond_book] = found;
    Companions {
        convert_ly,
        musicxml2ly,
        abc2ly,
        lilypond_book,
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

    #[test]
    fn version_ordering_is_numeric_and_not_lexicographic() {
        let mut versions = [
            LilyPondVersion::new(2, 100, 0),
            LilyPondVersion::new(2, 24, 0),
            LilyPondVersion::new(2, 26, 0),
            LilyPondVersion::new(2, 24, 4),
            LilyPondVersion::new(10, 0, 0),
        ];
        versions.sort_unstable();
        assert_eq!(
            versions.map(|version| version.to_string()),
            ["2.24.0", "2.24.4", "2.26.0", "2.100.0", "10.0.0"]
        );
    }

    #[test]
    fn the_scheme_list_is_parsed_exactly() {
        assert_eq!(
            LilyPondVersion::from_scheme_list("(2 26 0)"),
            Some(LilyPondVersion::new(2, 26, 0))
        );
        assert_eq!(
            LilyPondVersion::from_scheme_list("  (2 24 4)\n"),
            Some(LilyPondVersion::new(2, 24, 4))
        );
        // A near miss is refused rather than guessed at.
        assert_eq!(LilyPondVersion::from_scheme_list("(2 26)"), None);
        assert_eq!(LilyPondVersion::from_scheme_list("(2 26 0 1)"), None);
        assert_eq!(LilyPondVersion::from_scheme_list("2 26 0"), None);
        assert_eq!(LilyPondVersion::from_scheme_list("(2 26 x)"), None);
    }

    /// The Italian banner is a real regression risk, not a hypothetical one: it is what a
    /// developer on an Italian machine sees, and it is where a naive `split(' ')[2]` breaks.
    #[test]
    fn the_banner_is_parsed_in_every_locale() {
        for banner in [
            "GNU LilyPond 2.26.0 (running Guile 3.0)",
            "GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)",
            "GNU LilyPond 2.24.4 (running Guile 2.2)",
            // A future release that drops the parenthetical entirely.
            "GNU LilyPond 2.28.1",
        ] {
            assert!(
                LilyPondVersion::from_version_banner(banner).is_some(),
                "{banner}"
            );
        }

        assert_eq!(
            LilyPondVersion::from_version_banner("GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)"),
            Some(LilyPondVersion::new(2, 26, 0))
        );
        assert_eq!(LilyPondVersion::from_version_banner("bash 5.2.37"), None);
        assert_eq!(LilyPondVersion::from_version_banner(""), None);
    }

    #[test]
    fn the_guile_version_is_read_in_every_locale() {
        assert_eq!(
            guile_version_from_banner("GNU LilyPond 2.26.0 (running Guile 3.0)").as_deref(),
            Some("3.0")
        );
        assert_eq!(
            guile_version_from_banner("GNU LilyPond 2.26.0 (in esecuzione Guile 3.0)").as_deref(),
            Some("3.0")
        );
        assert_eq!(guile_version_from_banner("GNU LilyPond 2.28.1"), None);
    }

    #[test]
    fn a_two_part_version_has_patch_zero() {
        assert_eq!(
            "2.24".parse::<LilyPondVersion>().unwrap(),
            LilyPondVersion::new(2, 24, 0)
        );
        assert!("2".parse::<LilyPondVersion>().is_err());
        assert!("2.24.0.1".parse::<LilyPondVersion>().is_err());
        assert!("two.24".parse::<LilyPondVersion>().is_err());
        assert_eq!(
            "2.x".parse::<LilyPondVersion>().unwrap_err().text,
            "2.x".to_owned()
        );
    }

    #[test]
    fn a_development_release_is_recognised_by_its_odd_minor() {
        assert!(LilyPondVersion::new(2, 25, 28).is_development());
        assert!(!LilyPondVersion::new(2, 26, 0).is_development());
    }

    #[test]
    fn the_scheme_block_is_found_wherever_it_lands() {
        let before = format!(
            "{PROBE_BEGIN}\n(2 26 0)\n/opt/lily\n3.0.11\n{PROBE_END}\nOptions supported by …\n"
        );
        let after = format!(
            "Options supported by …\n{PROBE_BEGIN}\n(2 26 0)\n/opt/lily\n3.0.11\n{PROBE_END}\n"
        );
        let expected = SchemeBlock {
            version: "(2 26 0)".to_owned(),
            datadir: "/opt/lily".to_owned(),
            guile_version: "3.0.11".to_owned(),
        };
        assert_eq!(scheme_block(&before), Some(expected.clone()));
        assert_eq!(scheme_block(&after), Some(expected));
    }

    #[test]
    fn output_without_the_sentinels_yields_no_block() {
        assert_eq!(scheme_block("(2 26 0)\n/opt/lily\n3.0.11\n"), None);
        assert_eq!(scheme_block(&format!("{PROBE_BEGIN}\n(2 26 0)\n")), None);
    }

    #[test]
    fn a_probe_that_lost_its_guile_line_still_yields_a_block() {
        let text = format!("{PROBE_BEGIN}\n(2 26 0)\n/opt/lily\n{PROBE_END}\n");
        let block = scheme_block(&text).expect("two lines are enough");
        assert!(block.guile_version.is_empty());
    }

    #[test]
    fn a_quoted_scheme_string_loses_its_quotes_and_nothing_else() {
        assert_eq!(unquote_scheme_string("\"/opt/lily\""), "/opt/lily");
        assert_eq!(unquote_scheme_string("#f"), "#f");
        assert_eq!(unquote_scheme_string("'()"), "'()");
    }

    #[test]
    fn a_data_tree_is_rejected_by_name_when_it_lacks_scm_or_ly() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/opt/lily/ly/engraver-init.ly"), "");
        let binary = path("/usr/bin/lilypond");

        let error = validate_datadir(&filesystem, &binary, "/opt/lily").unwrap_err();
        assert!(
            matches!(
                error,
                ToolError::DatadirInvalid {
                    reason: DatadirProblem::NoScmDirectory,
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(
            error.to_string().contains("no `scm` subdirectory"),
            "{error}"
        );
    }

    #[test]
    fn a_data_tree_that_does_not_exist_is_named() {
        let filesystem = MemoryFileSystem::new();
        let error =
            validate_datadir(&filesystem, &path("/usr/bin/lilypond"), "/opt/lily").unwrap_err();
        assert!(
            matches!(
                error,
                ToolError::DatadirInvalid {
                    reason: DatadirProblem::Missing,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_relative_data_tree_is_refused() {
        let filesystem = MemoryFileSystem::new();
        let error = validate_datadir(&filesystem, &path("/usr/bin/lilypond"), "share/lilypond")
            .unwrap_err();
        assert!(
            matches!(
                error,
                ToolError::DatadirInvalid {
                    reason: DatadirProblem::NotAbsolute,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_valid_data_tree_yields_its_two_subdirectories() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/opt/lily/scm/lily/define-grobs.scm"), "");
        filesystem.insert_str(path("/opt/lily/ly/engraver-init.ly"), "");

        let (datadir, scm, ly) =
            validate_datadir(&filesystem, &path("/usr/bin/lilypond"), "/opt/lily").unwrap();
        assert_eq!(datadir, path("/opt/lily"));
        assert_eq!(scm, path("/opt/lily/scm"));
        assert_eq!(ly, path("/opt/lily/ly"));
    }

    #[test]
    fn companions_are_found_beside_the_binary_and_absences_are_reported() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/usr/bin/lilypond"), "");
        filesystem.insert_str(path("/usr/bin/convert-ly"), "");
        filesystem.insert_str(path("/usr/bin/lilypond-book"), "");

        let companions = companions_beside(&filesystem, &path("/usr/bin/lilypond"));
        assert_eq!(companions.convert_ly, Some(path("/usr/bin/convert-ly")));
        assert_eq!(companions.abc2ly, None);
        assert_eq!(
            companions
                .present()
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>(),
            ["convert-ly", "lilypond-book"]
        );
        assert_eq!(companions.missing(), ["musicxml2ly", "abc2ly"]);
    }

    #[test]
    fn a_companion_with_a_python_extension_is_found() {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path("/usr/bin/lilypond"), "");
        filesystem.insert_str(path("/usr/bin/musicxml2ly.py"), "");

        let companions = companions_beside(&filesystem, &path("/usr/bin/lilypond"));
        assert_eq!(
            companions.musicxml2ly,
            Some(path("/usr/bin/musicxml2ly.py"))
        );
    }
}
