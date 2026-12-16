// SPDX-License-Identifier: MIT OR Apache-2.0

//! Documentation discovery: finding the manuals that belong to an installation, and saying so
//! honestly when there are none.
//!
//! # What is being looked for
//!
//! The measurements this module is built on are in [`docs/DOCUMENTATION-SERVICE.md`][doc] §1, and
//! three of them decide its whole shape.
//!
//! **Documentation is a prefix overlay.** The official `lilypond-<version>-documentation.tar.xz`
//! unpacks `share/doc/lilypond/html` and `share/info`, and Debian's `lilypond-doc` package
//! installs the same pair. So this is not a table of absolute locations the way
//! [`crate::discovery`]'s is: it is two relative paths, probed against every prefix a toolchain
//! implies.
//!
//! **An installation usually does not carry its documentation.** The Homebrew LilyPond this
//! repository develops against ships none at all, and the official binary tarball is minimal by
//! its build scripts' own description. [`DocumentationReport::is_empty`] is therefore an ordinary
//! answer, not a failure, and the report keeps the rejected candidates so that "why does LilyForge
//! not find my manuals?" has one.
//!
//! **A tree states its own version.** `share/doc/lilypond/html/VERSION` holds exactly `2.26.0`,
//! so [`DocumentationRoot::version`] is read rather than assumed, and
//! [`DocumentationRoot::version_match`] can label a 2.24 manual being used to explain a 2.26
//! toolchain instead of quietly answering from the wrong release.
//!
//! # Why there is no platform table
//!
//! [`crate::discovery`] enumerates conventional *binary* locations because a user's LilyPond can be
//! anywhere. Documentation cannot: it is installed relative to a prefix, and the prefixes worth
//! probing are exactly the ones the toolchain itself names — the one its data tree sits in and the
//! one its binary sits in, which differ on Homebrew, where the binary is a link into a Cellar.
//! Adding `/usr/local` or `/opt/homebrew` as standing candidates would mean probing prefixes no
//! installed LilyPond pointed at, which is what [`crate::discovery::ToolchainDiscovery`]'s own rule
//! — nothing in a location table is invented — exists to prevent. A tree somewhere else is what
//! [`DocumentationDiscovery::with_configured_root`] and its setting are for.
//!
//! # Cost
//!
//! At most a dozen `metadata` calls and, for an HTML root, one small file read. No process is
//! spawned and no directory is walked, so there is nothing here to cancel; indexing the tree that
//! this module *finds* is the expensive part and owns its own cancellation.
//!
//! [doc]: https://github.com/LilyForge/LilyForge/blob/main/docs/DOCUMENTATION-SERVICE.md

pub mod cache;
pub mod index;
#[cfg(feature = "manual")]
pub mod manual;
pub mod serve;
pub mod texinfo;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileKind, FileSystem, OsFileSystem, VfsPath};
use std::sync::Arc;

use crate::docs::cache::{DocumentationCache, DocumentationFingerprint};
use crate::docs::index::{build as build_index, DocumentationIndex};
use crate::error::Result as ToolResult;
use crate::identify::{LilyPondVersion, Toolchain};

/// The HTML manuals' path relative to an installation prefix.
///
/// Observed identically in the official documentation tarball and in Debian's `lilypond-doc`.
pub const HTML_SUBPATH: &str = "share/doc/lilypond/html";

/// The Info manuals' path relative to an installation prefix.
pub const INFO_SUBPATH: &str = "share/info";

/// The HTML manuals' path relative to a `share` directory selected by the user.
const HTML_SHARE_SUBPATH: &str = "doc/lilypond/html";

/// The Info manuals' path relative to a `share` directory selected by the user.
const INFO_SHARE_SUBPATH: &str = "info";

/// The subdirectory that makes an HTML root an HTML root.
///
/// `share/doc/lilypond/html` also exists in installations that ship only a licence file, so the
/// marker is the manual tree itself rather than the directory that contains it.
const HTML_MARKER: &str = "Documentation";

/// The file an HTML root states its version in. Its entire content is a version, `2.26.0`.
const VERSION_FILE: &str = "VERSION";

/// The file that makes an Info directory a LilyPond Info directory.
///
/// `share/info` exists on virtually every Unix system and virtually never contains LilyPond, so
/// the marker is a manual, not the directory. The Notation Reference is the one manual present in
/// every documentation build.
const INFO_MARKER: &str = "lilypond-notation.info";

/// What to tell a user who has no local manuals.
///
/// Part of this crate rather than of the CLI or the IDE because neither is the only surface that
/// has to say it, and two copies of installation advice diverge — the reasoning
/// [`crate::discovery::Platform::installation_advice`] already applies to installing LilyPond
/// itself.
pub const MISSING_DOCUMENTATION_ADVICE: &str =
    "Most LilyPond packages do not include the manuals. Download the documentation archive for \
     your release from https://lilypond.org/all.html, unpack it, and point LilyForge at it.";

/// The largest `VERSION` file this module will read.
///
/// The real one is six bytes. A directory that has grown a `VERSION` of some other kind is not
/// read into memory to find that out.
const MAX_VERSION_FILE_BYTES: u64 = 64;

/// Which form a documentation tree is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DocumentationFormat {
    /// The HTML manuals: `share/doc/lilypond/html`, holding `Documentation/` and `VERSION`.
    ///
    /// Ordered first because it is the form the documentation browser renders and the one that
    /// carries the symbol anchors it resolves through.
    Html,
    /// The Info manuals: `share/info/lilypond-*.info`.
    Info,
}

impl std::fmt::Display for DocumentationFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Html => "HTML",
            Self::Info => "Info",
        })
    }
}

/// Which layer produced a documentation candidate.
///
/// Ordered by precedence: [`DocumentationSource::Configured`] is the smallest and wins, which is
/// what makes `sort` on this type do the right thing — the same arrangement
/// [`DiscoverySource`](crate::discovery::DiscoverySource) uses for binaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DocumentationSource {
    /// A root the user named, in configuration or on the command line.
    Configured,
    /// The prefix the toolchain's own data tree sits in.
    ///
    /// The most reliable one, because LilyPond reports its data tree itself:
    /// `<prefix>/share/lilypond/<version>` gives `<prefix>` exactly.
    DataTree,
    /// The prefix the toolchain's binary sits in.
    ///
    /// Differs from [`DocumentationSource::DataTree`] wherever the binary is a link into a
    /// versioned directory — every Homebrew installation, for one — so both are probed.
    Binary,
}

impl std::fmt::Display for DocumentationSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Configured => "the configured documentation root",
            Self::DataTree => "the data tree's prefix",
            Self::Binary => "the binary's prefix",
        })
    }
}

/// Why a candidate was not accepted as a documentation root.
///
/// Every variant is a distinct thing to tell a user, which is the whole reason rejections are
/// carried rather than dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DocumentationProblem {
    /// Nothing exists at the path.
    Missing,
    /// Something exists, but it is not a directory.
    NotADirectory,
    /// A `share/doc/lilypond/html` with no `Documentation/` inside it — an installation that
    /// shipped the licence files and not the manuals.
    NoManualTree,
    /// A `share/info` with no `lilypond-notation.info` in it — almost always somebody else's Info
    /// directory.
    NoInfoManuals,
}

impl std::fmt::Display for DocumentationProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Missing => "it does not exist",
            Self::NotADirectory => "it is not a directory",
            Self::NoManualTree => "it has no Documentation subdirectory",
            Self::NoInfoManuals => "it has no lilypond-notation.info",
        })
    }
}

/// One documentation tree, found and validated.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentationRoot {
    path: VfsPath,
    format: DocumentationFormat,
    version: Option<LilyPondVersion>,
    discovered_via: DocumentationSource,
}

impl DocumentationRoot {
    /// The directory itself: the HTML root, or the Info directory.
    #[must_use]
    pub const fn path(&self) -> &VfsPath {
        &self.path
    }

    /// Which form it is in.
    #[must_use]
    pub const fn format(&self) -> DocumentationFormat {
        self.format
    }

    /// The release this tree documents, when it says.
    ///
    /// Read from `VERSION` for an HTML root. `None` for an Info root, which carries no equivalent
    /// file — and `None` rather than a guess from the enclosing path, because a documentation tree
    /// unpacked into a prefix belonging to another version is exactly the case that has to be
    /// labelled.
    #[must_use]
    pub const fn version(&self) -> Option<LilyPondVersion> {
        self.version
    }

    /// Which layer found it.
    #[must_use]
    pub const fn discovered_via(&self) -> DocumentationSource {
        self.discovered_via
    }

    /// How this tree's version relates to `toolchain`'s.
    #[must_use]
    pub const fn version_match(&self, toolchain: LilyPondVersion) -> VersionMatch {
        match self.version {
            None => VersionMatch::Unstated,
            Some(documentation) if matches_release(documentation, toolchain) => {
                VersionMatch::Matching
            }
            Some(documentation) => VersionMatch::Mismatched {
                documentation,
                toolchain,
            },
        }
    }
}

/// Whether a documentation version and a toolchain version describe the same release.
///
/// Exact equality, including the patch level. LilyPond's own documentation is built from the same
/// tree as the binary and is versioned with it, so `2.26.0` documentation and a `2.26.1` binary are
/// two different builds — near neighbours, certainly, but the point of the labelling is to say
/// which one an answer came from, and a rule that hides a patch-level difference cannot.
const fn matches_release(documentation: LilyPondVersion, toolchain: LilyPondVersion) -> bool {
    documentation.major == toolchain.major
        && documentation.minor == toolchain.minor
        && documentation.patch == toolchain.patch
}

/// How a documentation tree's version relates to the toolchain being explained.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum VersionMatch {
    /// The same release.
    Matching,
    /// Different releases. Both are carried so that a surface can say which is which.
    Mismatched {
        /// What the documentation says it is.
        documentation: LilyPondVersion,
        /// What the toolchain is.
        toolchain: LilyPondVersion,
    },
    /// The tree does not state a version, so no claim is made either way.
    Unstated,
}

impl std::fmt::Display for VersionMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Matching => f.write_str("matches this LilyPond"),
            Self::Mismatched {
                documentation,
                toolchain,
            } => write!(
                f,
                "documents {documentation}, not this LilyPond {toolchain}"
            ),
            Self::Unstated => f.write_str("does not state which release it documents"),
        }
    }
}

/// A candidate that was probed and refused.
///
/// Surfaced so that an empty report can explain itself: which paths were looked at, where each one
/// came from, and what was wrong with it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RejectedRoot {
    /// The path that was probed.
    pub path: VfsPath,
    /// The layer that produced it.
    pub source: DocumentationSource,
    /// The form it would have been, had it been one.
    pub format: DocumentationFormat,
    /// What was wrong.
    pub problem: DocumentationProblem,
}

/// What one discovery run found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentationReport {
    /// Every root found, best first: by source precedence, then HTML before Info.
    pub roots: Vec<DocumentationRoot>,
    /// Every candidate refused, in the order they were probed.
    pub rejected: Vec<RejectedRoot>,
}

impl DocumentationReport {
    /// Whether nothing was found.
    ///
    /// The ordinary answer on an installation that ships no documentation, which is most of them.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    /// The root to use, if there is one: the highest-precedence source, HTML before Info.
    #[must_use]
    pub fn best(&self) -> Option<&DocumentationRoot> {
        self.roots.first()
    }

    /// The best root of a given form.
    #[must_use]
    pub fn best_of(&self, format: DocumentationFormat) -> Option<&DocumentationRoot> {
        self.roots.iter().find(|root| root.format == format)
    }
}

/// What [`DocumentationDiscovery::open`] found.
#[derive(Debug, Clone)]
pub struct OpenedDocumentation {
    /// Every root found and every candidate refused — the answer to "why is there no
    /// documentation?" when [`OpenedDocumentation::index`] is `None`.
    pub report: DocumentationReport,
    /// The HTML root the index describes, when there was one.
    pub root: Option<DocumentationRoot>,
    /// The index, or `None` when the installation carries no HTML manuals.
    pub index: Option<DocumentationIndex>,
    /// Whether the index was restored from the cache rather than built.
    pub from_cache: bool,
}

/// Finds the documentation belonging to a toolchain.
///
/// Holds the two things that make discovery testable without a real installation: the
/// [`FileSystem`], and the optional configured root. Unlike
/// [`ToolchainDiscovery`](crate::discovery::ToolchainDiscovery) it needs no `Platform` and no
/// `Environment`: the layout is the same on all three platforms, and this module reads no
/// environment variable at all.
#[derive(Debug, Clone)]
pub struct DocumentationDiscovery {
    filesystem: Arc<dyn FileSystem>,
    configured: Option<VfsPath>,
}

impl Default for DocumentationDiscovery {
    fn default() -> Self {
        Self::new()
    }
}

impl DocumentationDiscovery {
    /// Against the real filesystem, with no configured root.
    #[must_use]
    pub fn new() -> Self {
        Self {
            filesystem: Arc::new(OsFileSystem),
            configured: None,
        }
    }

    /// The same discovery against `filesystem`.
    #[must_use]
    pub fn with_filesystem(mut self, filesystem: Arc<dyn FileSystem>) -> Self {
        self.filesystem = filesystem;
        self
    }

    /// The same discovery with a root the user named.
    ///
    /// The path may be any of the four things a user plausibly points at: the HTML root itself,
    /// the Info directory itself, the `share` directory holding both, or a prefix — including the
    /// directory an official documentation tarball unpacks into, which *is* a prefix. All four are
    /// probed, so none of them has to be explained in the setting's description.
    #[must_use]
    pub fn with_configured_root(mut self, root: VfsPath) -> Self {
        self.configured = Some(root);
        self
    }

    /// The index for `toolchain`: from `cache` when it holds one that still describes the tree,
    /// built and stored when it does not.
    ///
    /// The one call a caller needs. Both the CLI and the IDE would otherwise repeat the same four
    /// steps — discover, fingerprint, look up, build and store — and two copies of that sequence
    /// are two chances to skip the fingerprint.
    ///
    /// **Blocks**: discovery is a handful of `metadata` calls, a cache hit adds a read of a file
    /// of a few megabytes, and a miss adds the build (contract AC-5). Cancellation is checked
    /// during the build (contract AC-3).
    ///
    /// # Errors
    ///
    /// [`ToolError::Cancelled`](crate::error::ToolError::Cancelled) if `token` is cancelled
    /// while building. A cache that cannot be
    /// *written* is not an error: the index was built and is returned, and the next call rebuilds
    /// it. A tree with no documentation is not an error either — it is
    /// [`OpenedDocumentation::index`] being `None`, with the report saying what was looked at.
    pub fn open(
        &self,
        toolchain: Option<&Toolchain>,
        cache: Option<&DocumentationCache>,
        token: &CancellationToken,
    ) -> ToolResult<OpenedDocumentation> {
        self.open_preferring(toolchain, None, cache, token)
    }

    /// [`DocumentationDiscovery::open`], opening the HTML root at `preferred` rather than the best
    /// one when discovery found a root there — the browser's version selector, for a machine that
    /// has more than one release's manuals.
    ///
    /// A preference discovery did not find falls back to the best root. The returned
    /// [`OpenedDocumentation::root`] is always the root actually opened, so a caller comparing it
    /// with what it asked for can tell the user that the choice is no longer available rather than
    /// labelling another release's manuals with it.
    ///
    /// # Errors
    ///
    /// As [`DocumentationDiscovery::open`].
    pub fn open_preferring(
        &self,
        toolchain: Option<&Toolchain>,
        preferred: Option<&VfsPath>,
        cache: Option<&DocumentationCache>,
        token: &CancellationToken,
    ) -> ToolResult<OpenedDocumentation> {
        let report = self.discover(toolchain);
        let chosen = preferred
            .and_then(|preferred| {
                report.roots.iter().find(|root| {
                    root.format == DocumentationFormat::Html && root.path == *preferred
                })
            })
            .or_else(|| report.best_of(DocumentationFormat::Html))
            .cloned();
        let Some(root) = chosen else {
            return Ok(OpenedDocumentation {
                report,
                root: None,
                index: None,
                from_cache: false,
            });
        };

        let fingerprint = DocumentationFingerprint::of(self.filesystem.as_ref(), &root).ok();
        if let (Some(cache), Some(fingerprint)) = (cache, fingerprint.as_ref()) {
            if let Some(index) = cache.get(fingerprint) {
                return Ok(OpenedDocumentation {
                    report,
                    root: Some(root),
                    index: Some(index),
                    from_cache: true,
                });
            }
        }

        let index = build_index(self.filesystem.as_ref(), &root, token)?;
        if let (Some(cache), Some(fingerprint)) = (cache, fingerprint.as_ref()) {
            // A cache that cannot be written costs a rebuild next time, which is not worth failing
            // a documentation lookup over.
            if let Err(error) = cache.put(fingerprint, index.clone()) {
                tracing::warn!(%error, "the documentation index could not be cached");
            }
        }

        Ok(OpenedDocumentation {
            report,
            root: Some(root),
            index: Some(index),
            from_cache: false,
        })
    }

    /// Find the documentation for `toolchain`, or for the configured root alone when there is no
    /// toolchain.
    ///
    /// `None` is a real case, not a convenience: a user who has unpacked the manuals but has not
    /// installed LilyPond yet is exactly the user who most needs to read them. Without a toolchain
    /// only [`DocumentationSource::Configured`] can produce a candidate, since the other two
    /// layers are derived from an installation's own prefixes.
    ///
    /// Never fails: an installation with no documentation produces an empty report carrying the
    /// candidates it refused, which is the explicit missing-manual state.
    #[must_use]
    pub fn discover(&self, toolchain: Option<&Toolchain>) -> DocumentationReport {
        let mut report = DocumentationReport::default();

        for (prefix, source) in self.prefixes(toolchain) {
            let configured_share =
                source == DocumentationSource::Configured && prefix.file_name() == Some("share");
            if configured_share {
                for (relative, format) in [
                    (HTML_SHARE_SUBPATH, DocumentationFormat::Html),
                    (INFO_SHARE_SUBPATH, DocumentationFormat::Info),
                ] {
                    if let Ok(candidate) = prefix.join(relative) {
                        self.probe(&candidate, format, source, &mut report);
                    }
                }
            } else {
                for format in [DocumentationFormat::Html, DocumentationFormat::Info] {
                    let Some(candidate) = subpath_for(&prefix, format) else {
                        continue;
                    };
                    self.probe(&candidate, format, source, &mut report);
                }
            }
            // A configured root may be the tree itself rather than a prefix containing one.
            if source == DocumentationSource::Configured && !configured_share {
                for format in [DocumentationFormat::Html, DocumentationFormat::Info] {
                    self.probe(&prefix, format, source, &mut report);
                }
            }
        }

        report.roots.sort_by(|left, right| {
            (left.discovered_via, left.format).cmp(&(right.discovered_via, right.format))
        });
        report.roots.dedup_by(|left, right| left.path == right.path);
        report
    }

    /// Probe one candidate, recording it as a root or as a rejection.
    ///
    /// A candidate already accepted at a higher-precedence source is not probed again: the first
    /// acceptance of a path is the one that describes how it was found.
    fn probe(
        &self,
        candidate: &VfsPath,
        format: DocumentationFormat,
        source: DocumentationSource,
        report: &mut DocumentationReport,
    ) {
        if report.roots.iter().any(|root| root.path == *candidate) {
            return;
        }
        match self.validate(candidate, format) {
            Ok(version) => report.roots.push(DocumentationRoot {
                path: candidate.clone(),
                format,
                version,
                discovered_via: source,
            }),
            Err(problem) => {
                // A prefix that simply has no documentation produces one `Missing` per format per
                // prefix, which is noise in the common case. Only a candidate that exists and was
                // refused for a reason, or a path the *user* named, is worth reporting.
                if problem != DocumentationProblem::Missing
                    || source == DocumentationSource::Configured
                {
                    report.rejected.push(RejectedRoot {
                        path: candidate.clone(),
                        source,
                        format,
                        problem,
                    });
                }
            }
        }
    }

    /// Whether `candidate` really is a documentation root of `format`, and what version it states.
    fn validate(
        &self,
        candidate: &VfsPath,
        format: DocumentationFormat,
    ) -> Result<Option<LilyPondVersion>, DocumentationProblem> {
        let Ok(metadata) = self.filesystem.metadata(candidate) else {
            return Err(DocumentationProblem::Missing);
        };
        if metadata.kind == FileKind::File {
            return Err(DocumentationProblem::NotADirectory);
        }

        match format {
            DocumentationFormat::Html => {
                let marker = candidate
                    .join(HTML_MARKER)
                    .map_err(|_| DocumentationProblem::NoManualTree)?;
                if !self.is_directory(&marker) {
                    return Err(DocumentationProblem::NoManualTree);
                }
                Ok(self.stated_version(candidate))
            }
            DocumentationFormat::Info => {
                let marker = candidate
                    .join(INFO_MARKER)
                    .map_err(|_| DocumentationProblem::NoInfoManuals)?;
                if !self.filesystem.exists(&marker) {
                    return Err(DocumentationProblem::NoInfoManuals);
                }
                Ok(None)
            }
        }
    }

    /// The version an HTML root states in its `VERSION` file, if it states a readable one.
    fn stated_version(&self, html_root: &VfsPath) -> Option<LilyPondVersion> {
        let path = html_root.join(VERSION_FILE).ok()?;
        let metadata = self.filesystem.metadata(&path).ok()?;
        if metadata.kind == FileKind::Directory || metadata.len > MAX_VERSION_FILE_BYTES {
            return None;
        }
        let bytes = self.filesystem.read(&path).ok()?;
        std::str::from_utf8(&bytes).ok()?.trim().parse().ok()
    }

    /// Whether `path` is a directory, or a link that may be one.
    ///
    /// [`FileSystem::metadata`] does not follow links, and `share/doc/lilypond` is a link on some
    /// packaged installations, so a link is accepted here for the same reason
    /// [`crate::discovery`] accepts one when looking for an executable.
    fn is_directory(&self, path: &VfsPath) -> bool {
        self.filesystem
            .metadata(path)
            .is_ok_and(|metadata| matches!(metadata.kind, FileKind::Directory | FileKind::Symlink))
    }

    /// The prefixes to probe, in precedence order, without duplicates.
    fn prefixes(&self, toolchain: Option<&Toolchain>) -> Vec<(VfsPath, DocumentationSource)> {
        let mut prefixes: Vec<(VfsPath, DocumentationSource)> = Vec::new();
        let mut push = |path: Option<VfsPath>, source| {
            if let Some(path) = path {
                if !prefixes.iter().any(|(existing, _)| *existing == path) {
                    prefixes.push((path, source));
                }
            }
        };

        push(self.configured.clone(), DocumentationSource::Configured);
        if let Some(toolchain) = toolchain {
            push(
                ancestor(toolchain.datadir(), 3),
                DocumentationSource::DataTree,
            );
            push(ancestor(toolchain.binary(), 2), DocumentationSource::Binary);
        }
        prefixes
    }
}

/// `path`'s `levels`-th parent, if it has one.
///
/// `<prefix>/share/lilypond/2.26.0` at three levels is `<prefix>`; `<prefix>/bin/lilypond` at two
/// is the same. Returns `None` rather than the filesystem root: a prefix of `/` would have this
/// module probing `/share/doc/lilypond/html`, which no installation produces.
fn ancestor(path: &VfsPath, levels: usize) -> Option<VfsPath> {
    let mut current = path.clone();
    for _ in 0..levels {
        let parent = current.parent()?;
        if parent.is_root() {
            return None;
        }
        current = parent;
    }
    Some(current)
}

/// `prefix` joined with the relative path `format` lives at.
fn subpath_for(prefix: &VfsPath, format: DocumentationFormat) -> Option<VfsPath> {
    let relative = match format {
        DocumentationFormat::Html => HTML_SUBPATH,
        DocumentationFormat::Info => INFO_SUBPATH,
    };
    prefix.join(relative).ok()
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write as _;

    use lilycore::vfs::MemoryFileSystem;

    use super::*;
    use crate::capability::Capabilities;
    use crate::discovery::DiscoverySource;

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    fn version(text: &str) -> LilyPondVersion {
        text.parse().expect("the test version is well formed")
    }

    fn capabilities() -> Capabilities {
        Capabilities::from_option_help(
            "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
        )
        .expect("the listing is well formed")
    }

    /// A toolchain whose binary and data tree both sit under `prefix`, the ordinary arrangement.
    fn toolchain_under(prefix: &str, release: &str) -> Toolchain {
        Toolchain::from_parts(
            path(&format!("{prefix}/bin/lilypond")),
            version(release),
            path(&format!("{prefix}/share/lilypond/{release}")),
            capabilities(),
            DiscoverySource::Path,
        )
    }

    /// The official documentation tarball's two trees, unpacked over `prefix`.
    fn unpack_documentation(filesystem: &MemoryFileSystem, prefix: &str, release: &str) {
        filesystem.insert_str(
            path(&format!("{prefix}/{HTML_SUBPATH}/{VERSION_FILE}")),
            &format!("{release}\n"),
        );
        filesystem.insert_str(
            path(&format!(
                "{prefix}/{HTML_SUBPATH}/{HTML_MARKER}/notation/writing-pitches.html"
            )),
            "<title>1.1 Writing pitches (LilyPond Notation Reference)</title>",
        );
        filesystem.insert_str(
            path(&format!("{prefix}/{INFO_SUBPATH}/{INFO_MARKER}")),
            "This is lilypond-notation.info",
        );
    }

    #[test]
    fn an_installation_with_no_documentation_is_an_empty_report_carrying_no_noise() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        // The Homebrew case, measured on the development machine: a data tree and nothing else.
        filesystem.insert_str(path("/opt/homebrew/share/lilypond/2.26.0/scm/lily.scm"), "");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain_under("/opt/homebrew", "2.26.0")));

        assert!(report.is_empty(), "no documentation is installed");
        assert_eq!(report.best(), None);
        assert!(
            report.rejected.is_empty(),
            "a prefix that simply has no documentation is not four rejections: {:?}",
            report.rejected
        );
    }

    #[test]
    fn the_official_tarball_layout_is_found_from_the_data_tree_prefix() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain_under("/usr/local", "2.26.0")));

        assert_eq!(report.roots.len(), 2, "both trees: {:?}", report.roots);
        let html = report.best().expect("an HTML root");
        assert_eq!(html.format(), DocumentationFormat::Html);
        assert_eq!(html.path(), &path("/usr/local/share/doc/lilypond/html"));
        assert_eq!(html.discovered_via(), DocumentationSource::DataTree);
        assert_eq!(
            report
                .best_of(DocumentationFormat::Info)
                .map(DocumentationRoot::path),
            Some(&path("/usr/local/share/info"))
        );
    }

    #[test]
    fn an_html_root_states_its_own_version_and_an_info_directory_does_not() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain_under("/usr/local", "2.26.0")));

        assert_eq!(
            report
                .best_of(DocumentationFormat::Html)
                .and_then(DocumentationRoot::version),
            Some(version("2.26.0")),
            "read from VERSION, not inferred from the path"
        );
        assert_eq!(
            report
                .best_of(DocumentationFormat::Info)
                .and_then(DocumentationRoot::version),
            None,
            "an Info tree carries no version file, and the prefix is not evidence"
        );
    }

    #[test]
    fn documentation_for_another_release_is_labelled_rather_than_used_silently() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        // A 2.24 documentation tarball unpacked over a 2.26 installation: the exact case the design
        // requires to be labelled.
        unpack_documentation(&filesystem, "/usr/local", "2.24.4");
        let toolchain = toolchain_under("/usr/local", "2.26.0");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain));

        let html = report
            .best_of(DocumentationFormat::Html)
            .expect("an HTML root");
        assert_eq!(
            html.version_match(toolchain.version()),
            VersionMatch::Mismatched {
                documentation: version("2.24.4"),
                toolchain: version("2.26.0"),
            }
        );
        assert_eq!(
            html.version_match(toolchain.version()).to_string(),
            "documents 2.24.4, not this LilyPond 2.26.0"
        );
    }

    #[test]
    fn a_patch_level_difference_is_a_mismatch_because_the_docs_are_built_with_the_binary() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");
        let toolchain = toolchain_under("/usr/local", "2.26.1");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain));

        assert!(matches!(
            report
                .best_of(DocumentationFormat::Html)
                .expect("an HTML root")
                .version_match(toolchain.version()),
            VersionMatch::Mismatched { .. }
        ));
    }

    #[test]
    fn an_info_directory_that_is_somebody_elses_is_refused() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        // Every Unix has one of these, and almost none of them contain LilyPond.
        filesystem.insert_str(
            path("/usr/share/info/autoconf.info"),
            "This is autoconf.info",
        );

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain_under("/usr", "2.26.0")));

        assert!(report.is_empty());
        let refusal = report
            .rejected
            .iter()
            .find(|rejected| rejected.format == DocumentationFormat::Info);
        assert_eq!(
            refusal.map(|rejected| rejected.problem),
            Some(DocumentationProblem::NoInfoManuals),
            "the directory exists, so the refusal is reported: {:?}",
            report.rejected
        );
    }

    #[test]
    fn an_html_directory_with_no_manual_tree_is_refused() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        // An installation that shipped the licences and not the manuals.
        filesystem.insert_str(path("/usr/local/share/doc/lilypond/html/COPYING"), "GPL");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain_under("/usr/local", "2.26.0")));

        assert!(report.is_empty());
        assert_eq!(
            report
                .rejected
                .iter()
                .find(|rejected| rejected.format == DocumentationFormat::Html)
                .map(|rejected| rejected.problem),
            Some(DocumentationProblem::NoManualTree)
        );
    }

    #[test]
    fn a_configured_root_may_be_the_tree_share_directory_or_prefix_above_it() {
        let memory = MemoryFileSystem::new();
        unpack_documentation(
            &memory,
            "/somewhere/lilypond-2.26.0-documentation",
            "2.26.0",
        );
        let filesystem: Arc<dyn FileSystem> = Arc::new(memory);
        let toolchain = toolchain_under("/opt/homebrew", "2.26.0");

        // As a prefix: what the tarball actually unpacks into.
        let as_prefix = DocumentationDiscovery::new()
            .with_filesystem(Arc::clone(&filesystem))
            .with_configured_root(path("/somewhere/lilypond-2.26.0-documentation"))
            .discover(Some(&toolchain));
        assert_eq!(
            as_prefix.best().map(DocumentationRoot::path),
            Some(&path(
                "/somewhere/lilypond-2.26.0-documentation/share/doc/lilypond/html"
            ))
        );
        assert_eq!(
            as_prefix.best().map(DocumentationRoot::discovered_via),
            Some(DocumentationSource::Configured)
        );

        // As the shared data directory: what a user browsing the unpacked archive may select.
        let as_share = DocumentationDiscovery::new()
            .with_filesystem(Arc::clone(&filesystem))
            .with_configured_root(path("/somewhere/lilypond-2.26.0-documentation/share"))
            .discover(Some(&toolchain));
        assert_eq!(
            as_share
                .best_of(DocumentationFormat::Html)
                .map(DocumentationRoot::path),
            Some(&path(
                "/somewhere/lilypond-2.26.0-documentation/share/doc/lilypond/html"
            ))
        );
        assert_eq!(
            as_share
                .best_of(DocumentationFormat::Info)
                .map(DocumentationRoot::path),
            Some(&path("/somewhere/lilypond-2.26.0-documentation/share/info"))
        );
        assert!(
            as_share
                .rejected
                .iter()
                .all(|rejected| rejected.source != DocumentationSource::Configured),
            "the selected share directory is a valid root, not a refusal: {:?}",
            as_share.rejected
        );

        // As the tree itself: what a user who browsed to the manuals will paste.
        let as_tree = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .with_configured_root(path(
                "/somewhere/lilypond-2.26.0-documentation/share/doc/lilypond/html",
            ))
            .discover(Some(&toolchain));
        assert_eq!(
            as_tree.best().map(DocumentationRoot::path),
            Some(&path(
                "/somewhere/lilypond-2.26.0-documentation/share/doc/lilypond/html"
            ))
        );
    }

    #[test]
    fn a_configured_root_that_holds_nothing_is_reported_because_the_user_named_it() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .with_configured_root(path("/where/the/user/thought"))
            .discover(Some(&toolchain_under("/opt/homebrew", "2.26.0")));

        assert!(report.is_empty());
        assert!(
            report.rejected.iter().any(|rejected| rejected.source
                == DocumentationSource::Configured
                && rejected.problem == DocumentationProblem::Missing),
            "a path the user named is reported even when it is simply absent: {:?}",
            report.rejected
        );
    }

    #[test]
    fn the_binarys_prefix_is_probed_too_because_homebrew_links_its_binary() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        // Homebrew's real arrangement: the data tree is in the Cellar, the binary is a link in
        // the prefix, and a documentation tarball unpacked with `brew --prefix` lands on the
        // latter. Only the binary's prefix finds it.
        unpack_documentation(&filesystem, "/opt/homebrew", "2.26.0");
        let toolchain = Toolchain::from_parts(
            path("/opt/homebrew/bin/lilypond"),
            version("2.26.0"),
            path("/opt/homebrew/Cellar/lilypond/2.26.0/share/lilypond/2.26.0"),
            capabilities(),
            DiscoverySource::Path,
        );

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain));

        assert_eq!(
            report.best().map(DocumentationRoot::discovered_via),
            Some(DocumentationSource::Binary),
            "the data tree's prefix is the Cellar, which has no documentation in it"
        );
    }

    #[test]
    fn a_version_file_that_is_not_a_version_leaves_the_claim_unstated() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");
        filesystem.insert_str(
            path("/usr/local/share/doc/lilypond/html/VERSION"),
            "the next one",
        );
        let toolchain = toolchain_under("/usr/local", "2.26.0");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain));

        let html = report
            .best_of(DocumentationFormat::Html)
            .expect("an HTML root");
        assert_eq!(html.version(), None);
        assert_eq!(
            html.version_match(toolchain.version()),
            VersionMatch::Unstated
        );
        assert_eq!(
            html.version_match(toolchain.version()).to_string(),
            "does not state which release it documents",
            "an unreadable version makes no claim in either direction"
        );
    }

    #[test]
    fn roots_are_ordered_by_precedence_and_then_html_before_info() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");
        unpack_documentation(&filesystem, "/elsewhere", "2.26.0");

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .with_configured_root(path("/elsewhere"))
            .discover(Some(&toolchain_under("/usr/local", "2.26.0")));

        let order: Vec<_> = report
            .roots
            .iter()
            .map(|root| (root.discovered_via(), root.format()))
            .collect();
        assert_eq!(
            order,
            vec![
                (DocumentationSource::Configured, DocumentationFormat::Html),
                (DocumentationSource::Configured, DocumentationFormat::Info),
                (DocumentationSource::DataTree, DocumentationFormat::Html),
                (DocumentationSource::DataTree, DocumentationFormat::Info),
            ]
        );
    }

    #[test]
    fn a_preferred_root_is_opened_and_one_that_was_not_found_falls_back_visibly() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "/usr/local", "2.26.0");
        unpack_documentation(&filesystem, "/elsewhere", "2.24.4");
        let discovery = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .with_configured_root(path("/elsewhere"));
        let toolchain = toolchain_under("/usr/local", "2.26.0");
        let token = CancellationToken::new();
        let opened_path = |preferred: Option<&str>| {
            let preferred = preferred.map(path);
            discovery
                .open_preferring(Some(&toolchain), preferred.as_ref(), None, &token)
                .expect("opened")
                .root
                .map(|root| root.path().to_string())
        };

        let configured = format!("/elsewhere/{HTML_SUBPATH}");
        let beside = format!("/usr/local/{HTML_SUBPATH}");
        assert_eq!(
            opened_path(None),
            Some(configured.clone()),
            "the best root, when nothing is preferred"
        );
        assert_eq!(
            opened_path(Some(&beside)),
            Some(beside.clone()),
            "the manuals beside the toolchain, when the reader chose them over the configured ones"
        );
        assert_eq!(
            opened_path(Some(&format!("/usr/local/{INFO_SUBPATH}"))),
            Some(configured.clone()),
            "an Info root is not something the browser can open"
        );
        assert_eq!(
            opened_path(Some("/gone")),
            Some(configured),
            "a preference discovery no longer finds is not honoured, and the root returned says so"
        );
    }

    /// The environment variable naming a real, unpacked documentation prefix.
    ///
    /// Set it to the directory an official `lilypond-<version>-documentation.tar.xz` was unpacked
    /// into — the one that directly contains `share/` — and this test runs against the real
    /// filesystem instead of a constructed one. Unset, it says so and does nothing, in the shape
    /// `lilyfixtures::require_lilypond` established for tests that need something the machine may
    /// not have.
    const REAL_PREFIX_VARIABLE: &str = "LILYFORGE_TEST_DOCUMENTATION_PREFIX";

    #[test]
    fn a_real_unpacked_documentation_tarball_is_found_and_states_its_version() {
        let Some(prefix) = std::env::var_os(REAL_PREFIX_VARIABLE) else {
            // To stderr, for the same reason `lilyfixtures`' own gate announces there: a test
            // binary usually has no tracing subscriber, and a skip that nobody sees is a suite
            // that looks complete when it is not.
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilytool: SKIPPING — {REAL_PREFIX_VARIABLE} is not set, so the real \
                 documentation tree test does nothing. Set it to the directory an official \
                 documentation tarball was unpacked into."
            );
            return;
        };
        let prefix = path(
            prefix
                .to_str()
                .expect("the prefix is valid UTF-8, as every VfsPath is"),
        );

        // The real filesystem, and a toolchain asserted to live at that prefix.
        let toolchain = Toolchain::from_parts(
            prefix.join("bin/lilypond").expect("a valid join"),
            version("2.26.0"),
            prefix.join("share/lilypond/2.26.0").expect("a valid join"),
            capabilities(),
            DiscoverySource::Path,
        );

        let report = DocumentationDiscovery::new().discover(Some(&toolchain));

        let html = report
            .best_of(DocumentationFormat::Html)
            .expect("the tarball's HTML tree");
        assert_eq!(
            html.path(),
            &prefix.join(HTML_SUBPATH).expect("a valid join")
        );
        assert_eq!(
            html.version(),
            Some(version("2.26.0")),
            "read out of the real VERSION file"
        );
        assert_eq!(
            html.version_match(toolchain.version()),
            VersionMatch::Matching
        );

        let info = report
            .best_of(DocumentationFormat::Info)
            .expect("the tarball's Info tree");
        assert_eq!(
            info.path(),
            &prefix.join(INFO_SUBPATH).expect("a valid join")
        );
    }

    #[test]
    fn a_prefix_of_the_filesystem_root_is_not_probed() {
        let filesystem = Arc::new(MemoryFileSystem::new());
        unpack_documentation(&filesystem, "", "2.26.0");
        let toolchain = Toolchain::from_parts(
            path("/lilypond"),
            version("2.26.0"),
            path("/share/lilypond/2.26.0"),
            capabilities(),
            DiscoverySource::Path,
        );

        let report = DocumentationDiscovery::new()
            .with_filesystem(filesystem)
            .discover(Some(&toolchain));

        assert!(
            report.is_empty(),
            "nothing installs its manuals at the filesystem root: {:?}",
            report.roots
        );
    }
}
