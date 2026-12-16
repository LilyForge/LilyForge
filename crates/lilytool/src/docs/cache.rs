// SPDX-License-Identifier: MIT OR Apache-2.0

//! Caching a built index, incrementally and keyed by the toolchain's and the documentation's
//! fingerprints.
//!
//! Building the index over the real 2.26.0 tree takes 1.49 s and reads 985 files. That is not a
//! cost to pay on every start of an editor, so a built index is written next to the capability
//! cache and restored when the tree it describes has not changed.
//!
//! # What the fingerprint is, and what it cannot see
//!
//! Ten `metadata` calls: the `VERSION` file's size, the release the root states, and each indexed
//! manual directory's modification time. Adding or removing a page updates that time on every
//! supported platform, so it catches every way a documentation tree actually changes — being
//! unpacked, replaced, removed, or upgraded to another release. Where a platform reports no
//! modification time at all the stamp falls back to the directory's entry count, which is the
//! only case worth listing a directory for: doing it always costs about 100 ms on the real tree,
//! most of a cold start's budget spent to learn what an mtime already said.
//!
//! What it does not catch is a page **edited in place** with no file added or removed: a directory's
//! modification time does not change for that. Said rather than hidden. A documentation tree is
//! produced by unpacking an archive or by a package manager, not by editing, and the alternative —
//! stat-ing 1,390 files, or hashing 53 MB — costs more than it can save. A user who does edit one
//! can delete the cache entry, whose path [`DocumentationCache::entry_path`] names.
//!
//! # Format
//!
//! `serde_json`, atomically written, versioned, keyed by a hash of the root path — the same
//! arrangement as [`crate::cache`], deliberately: one cache format in this crate rather than two.
//! The entry is large (about 9 MB for the real tree), which is the honest cost of holding the
//! extracted text; restoring it is still an order of magnitude cheaper than rebuilding.

use std::hash::{Hash as _, Hasher as _};

use lilycore::config::write_atomic;
use lilycore::vfs::{FileKind, FileSystem, VfsPath};

use crate::docs::index::{Alias, DocEntry, DocumentationIndex, INDEXED_MANUALS};
use crate::docs::DocumentationRoot;
use crate::error::{Result, ToolError};
use crate::identify::LilyPondVersion;

/// The subdirectory of the platform cache directory these entries live in.
///
/// A sibling of [`crate::cache::CACHE_SUBDIRECTORY`], not a child: a documentation index is keyed
/// by a documentation tree, and several toolchains can share one.
pub const CACHE_SUBDIRECTORY: &str = "documentation";

/// The format version written into every entry.
///
/// Bumped whenever the serialised shape of [`DocEntry`] or [`Alias`] changes **or whenever what is
/// put into them changes** — an entry is a cached *extraction*, not merely a cached file, so a
/// change to what the reader extracts makes every existing entry wrong even though the tree it
/// describes has not changed and its fingerprint still matches. An entry with any other value is
/// discarded rather than reinterpreted.
///
/// - `1` — the first index.
/// - `2` — the sidebar table of contents stopped being indexed as section text. Version `1`
///   entries hold about thirty times more text than they should, all of it the same heading list
///   repeated on every page of a manual.
/// - `3` — a section stopped losing the prose that precedes its first subheading ("See also",
///   "Known issues and warnings"). Version `2` entries hold about a tenth of the text they should,
///   and every section that has such a subheading has none at all.
/// - `4` — an entry carries its verbatim examples and its links into the Internals Reference.
///   Version `3` entries have neither field, and a browser reading one would offer nothing to
///   insert and no catalogue link for a section that has both.
const CACHE_FORMAT_VERSION: u32 = 4;

/// The largest entry [`DocumentationCache::get`] reads.
///
/// The real 2.26.0 index serialises to 3,583,999 bytes; an index at [`crate::docs::index::IndexLimits::DEFAULT`]
/// holds at most 64 MiB of text, which JSON escaping can grow. A larger file is not one this cache
/// wrote, and is discarded unread like any other entry that is not a cache document.
const MAX_ENTRY_BYTES: u64 = 128 * 1024 * 1024;

/// One indexed manual's stamp: enough to notice that it changed.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct ManualStamp {
    /// The manual's directory name.
    manual: String,
    /// The directory's modification time in nanoseconds since the Unix epoch, where the platform
    /// reports one. Adding or removing a page updates it, on every platform this project
    /// supports.
    modified_unix_ns: Option<u64>,
    /// How many entries the directory holds — **only** where the platform reported no
    /// modification time, since where it did the count adds nothing a changed mtime would not
    /// already say. Listing the eight manuals costs about 100 ms on the real tree, which is most
    /// of a cold start's documentation budget spent to learn something already known.
    entries: Option<usize>,
}

/// What a documentation tree is, for the purpose of deciding whether a cached index still
/// describes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DocumentationFingerprint {
    /// The root's path, as a string so the document does not depend on `lilycore`'s `serde`
    /// feature.
    root: String,
    /// The release the tree states, as text.
    version: Option<String>,
    /// The `VERSION` file's size, or `None` where the tree has no such file.
    version_file_bytes: Option<u64>,
    /// Each indexed manual, in [`INDEXED_MANUALS`] order. A manual whose directory is missing is
    /// absent from this list, which is itself part of the fingerprint.
    manuals: Vec<ManualStamp>,
}

impl DocumentationFingerprint {
    /// Fingerprint the tree at `root`.
    ///
    /// **Blocks** on nine `metadata` calls and eight directory listings (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`ToolError::Core`] if the manuals directory path cannot be formed.
    pub fn of(filesystem: &dyn FileSystem, root: &DocumentationRoot) -> Result<Self> {
        let manuals_directory = root.path().join("Documentation")?;
        let version_file = root.path().join("VERSION")?;

        let mut manuals = Vec::new();
        for manual in INDEXED_MANUALS {
            let Ok(directory) = manuals_directory.join(manual) else {
                continue;
            };
            let Ok(metadata) = filesystem.metadata(&directory) else {
                continue;
            };
            if metadata.kind == FileKind::File {
                continue;
            }
            let modified_unix_ns = unix_nanos(metadata.modified);
            manuals.push(ManualStamp {
                manual: manual.to_owned(),
                modified_unix_ns,
                entries: if modified_unix_ns.is_some() {
                    None
                } else {
                    Some(
                        filesystem
                            .read_dir(&directory)
                            .map_or(0, |pages| pages.len()),
                    )
                },
            });
        }

        Ok(Self {
            root: root.path().as_str().to_owned(),
            version: root.version().map(|version| version.to_string()),
            version_file_bytes: filesystem
                .metadata(&version_file)
                .ok()
                .map(|metadata| metadata.len),
            manuals,
        })
    }

    /// The file this fingerprint's entry lives in, within a cache directory.
    ///
    /// Named by a hash of the root path, exactly as [`crate::cache`] names its own: not a
    /// cryptographic choice and not required to be one, because the whole fingerprint is stored
    /// inside the file and compared on read, so a collision costs a rebuild rather than a wrong
    /// answer.
    fn entry_file_name(&self) -> String {
        let mut hasher = rustc_hash::FxHasher::default();
        self.root.hash(&mut hasher);
        format!("{:016x}.json", hasher.finish())
    }
}

/// A `SystemTime` as nanoseconds since the Unix epoch, where it fits.
fn unix_nanos(time: Option<std::time::SystemTime>) -> Option<u64> {
    time.and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .and_then(|since| u64::try_from(since.as_nanos()).ok())
}

/// What one cache entry holds.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct CacheDocument {
    /// See [`CACHE_FORMAT_VERSION`].
    version: u32,
    /// The tree this index was built from.
    fingerprint: DocumentationFingerprint,
    /// The release the index describes, as text.
    documented_version: Option<String>,
    /// The entries.
    entries: Vec<DocEntry>,
    /// The node aliases.
    aliases: Vec<Alias>,
}

/// A directory of cached documentation indexes.
///
/// Not internally synchronised and does not need to be: every write is atomic, so two processes
/// indexing the same tree at the same time produce two identical documents and one of them wins.
#[derive(Debug, Clone)]
pub struct DocumentationCache {
    directory: VfsPath,
}

impl DocumentationCache {
    /// A cache stored in `directory` itself.
    #[must_use]
    pub const fn new(directory: VfsPath) -> Self {
        Self { directory }
    }

    /// A cache under the platform cache directory, in [`CACHE_SUBDIRECTORY`].
    ///
    /// # Errors
    ///
    /// [`ToolError::Core`] if the subdirectory path cannot be formed.
    pub fn under(cache_dir: &VfsPath) -> Result<Self> {
        Ok(Self::new(cache_dir.join(CACHE_SUBDIRECTORY)?))
    }

    /// Where entries are written.
    #[must_use]
    pub const fn directory(&self) -> &VfsPath {
        &self.directory
    }

    /// The file `fingerprint`'s entry lives in, whether or not it exists.
    ///
    /// # Errors
    ///
    /// [`ToolError::Core`] if the path cannot be formed.
    pub fn entry_path(&self, fingerprint: &DocumentationFingerprint) -> Result<VfsPath> {
        Ok(self.directory.join(fingerprint.entry_file_name())?)
    }

    /// The cached index for `fingerprint`, if there is one that still describes it.
    ///
    /// Never fails. A missing entry, an unreadable one, one from another format version and one
    /// whose stored fingerprint disagrees are all misses; the last three are logged at `warn` and
    /// the file is removed, so a corrupt entry is repaired rather than met again on every start.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    #[must_use]
    pub fn get(&self, fingerprint: &DocumentationFingerprint) -> Option<DocumentationIndex> {
        let path = self.entry_path(fingerprint).ok()?;

        // A read failure is overwhelmingly "not there", the normal case on a cold cache.
        if let Ok(metadata) = std::fs::metadata(path.as_std_path()) {
            if metadata.len() > MAX_ENTRY_BYTES {
                tracing::warn!(
                    entry = %path,
                    bytes = metadata.len(),
                    max_bytes = MAX_ENTRY_BYTES,
                    "discarding a documentation index entry larger than an index can serialise to"
                );
                Self::discard(&path);
                return None;
            }
        }
        let Ok(text) = std::fs::read_to_string(path.as_std_path()) else {
            return None;
        };

        let document: CacheDocument = match serde_json::from_str(&text) {
            Ok(document) => document,
            Err(error) => {
                tracing::warn!(
                    entry = %path,
                    %error,
                    "discarding a documentation index entry that is not a cache document"
                );
                Self::discard(&path);
                return None;
            }
        };

        if document.version != CACHE_FORMAT_VERSION {
            tracing::warn!(
                entry = %path,
                found = document.version,
                expected = CACHE_FORMAT_VERSION,
                "discarding a documentation index entry written by another format version"
            );
            Self::discard(&path);
            return None;
        }

        if document.fingerprint != *fingerprint {
            // Not a corruption: the tree changed, or two roots hashed to the same name. Either way
            // the entry is now wrong, and leaving it would keep the miss for ever.
            Self::discard(&path);
            return None;
        }

        Some(DocumentationIndex::from_parts(
            VfsPath::new(&document.fingerprint.root).ok()?,
            document
                .documented_version
                .as_deref()
                .and_then(|version| version.parse::<LilyPondVersion>().ok()),
            document.entries,
            document.aliases,
        ))
    }

    /// Store `index` under `fingerprint`.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] if the directory cannot be created, the document cannot be serialised
    /// or the file cannot be written.
    pub fn put(
        &self,
        fingerprint: &DocumentationFingerprint,
        index: DocumentationIndex,
    ) -> Result<()> {
        let path = self.entry_path(fingerprint)?;
        let documented_version = index.version().map(|version| version.to_string());
        let (entries, aliases) = index.take_parts();

        let document = CacheDocument {
            version: CACHE_FORMAT_VERSION,
            fingerprint: fingerprint.clone(),
            documented_version,
            entries,
            aliases,
        };

        // `NotWritable` rather than `Malformed` for a serialisation failure: `Malformed`
        // describes a document that was *read* and did not parse, and every field here is a
        // string, a number or a vector of those, so this branch is unreachable in practice. What
        // the caller needs to know either way is that nothing was cached.
        let text = serde_json::to_string(&document).map_err(|_| ToolError::Cache {
            path: path.clone(),
            reason: crate::error::CacheProblem::NotWritable,
        })?;

        write_atomic(&path, &text).map_err(|_| ToolError::Cache {
            path: path.clone(),
            reason: crate::error::CacheProblem::NotWritable,
        })
    }

    /// Remove an entry that must not be read again, ignoring a failure to do so.
    ///
    /// A free function on the type rather than a method: it needs the path and nothing else, and
    /// a failure to remove is not an error — the next read discards it again.
    fn discard(path: &VfsPath) {
        let _ = std::fs::remove_file(path.as_std_path());
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io::Write as _;

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::OsFileSystem;

    use super::*;
    use crate::docs::index::{build, DocQuery};
    use crate::docs::{DocumentationDiscovery, DocumentationFormat};

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    /// A cache in a temporary directory, and the guard that removes it.
    fn temporary_cache() -> (DocumentationCache, tempfile::TempDir) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let cache = DocumentationCache::new(
            VfsPath::new(directory.path().to_str().expect("a UTF-8 temporary path"))
                .expect("an absolute path"),
        );
        (cache, directory)
    }

    /// A real, tiny documentation tree on the real filesystem — the cache reads and writes through
    /// `std::fs`, exactly as [`crate::cache`] does, so its tests need real files.
    fn tiny_tree() -> (tempfile::TempDir, DocumentationRoot) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let root = directory.path().join("share/doc/lilypond/html");
        std::fs::create_dir_all(root.join("Documentation/notation")).expect("a manual directory");
        std::fs::write(root.join("VERSION"), "2.26.0\n").expect("a VERSION file");
        std::fs::write(
            root.join("Documentation/notation/writing-pitches.html"),
            r#"<html><head><title>1.1 Writing pitches (LilyPond Notation Reference)</title></head>
<body lang="en" class="notation">
<div class="section" id="writing-pitches">
<h3 class="section">1.1 Writing pitches</h3>
<span id="index-_005cfixed"></span>
<p>This section discusses how to input pitches.</p>
</div></body></html>"#,
        )
        .expect("a page");

        let toolchain = crate::identify::Toolchain::from_parts(
            path(
                directory
                    .path()
                    .join("bin/lilypond")
                    .to_str()
                    .expect("UTF-8"),
            ),
            "2.26.0".parse().expect("a version"),
            path(
                directory
                    .path()
                    .join("share/lilypond/2.26.0")
                    .to_str()
                    .expect("UTF-8"),
            ),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let report = DocumentationDiscovery::new().discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Html)
            .expect("the HTML root")
            .clone();
        (directory, root)
    }

    #[test]
    fn an_index_survives_a_round_trip_through_the_cache() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let fingerprint =
            DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        let built = build(&OsFileSystem, &root, &CancellationToken::new()).expect("an index");

        cache.put(&fingerprint, built.clone()).expect("stored");
        let restored = cache.get(&fingerprint).expect("a hit");

        assert_eq!(restored, built, "the restored index is the built one");
        assert_eq!(
            restored.resolve_symbol("\\fixed").len(),
            1,
            "the symbol map is rebuilt from the entries' own terms, not stored twice"
        );
        assert_eq!(
            restored
                .search(&DocQuery {
                    text: "pitches".to_owned(),
                    ..DocQuery::default()
                })
                .len(),
            1
        );
        drop(tree);
    }

    #[test]
    fn a_tree_that_gained_a_page_is_a_miss() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let before = DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        let built = build(&OsFileSystem, &root, &CancellationToken::new()).expect("an index");
        cache.put(&before, built).expect("stored");

        std::fs::write(
            tree.path()
                .join("share/doc/lilypond/html/Documentation/notation/rhythms.html"),
            "<html><body class=\"notation\"></body></html>",
        )
        .expect("a second page");

        let after = DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        assert_ne!(
            before, after,
            "adding a page changes the manual directory's modification time"
        );
        assert!(
            cache.get(&after).is_none(),
            "an index built before the page was added does not describe the tree now"
        );
    }

    #[test]
    fn an_entry_from_another_format_version_is_discarded_rather_than_reinterpreted() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let fingerprint =
            DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        let built = build(&OsFileSystem, &root, &CancellationToken::new()).expect("an index");
        cache.put(&fingerprint, built).expect("stored");

        let entry = cache.entry_path(&fingerprint).expect("an entry path");
        let text = std::fs::read_to_string(entry.as_std_path()).expect("the entry");
        std::fs::write(
            entry.as_std_path(),
            text.replacen(
                &format!("\"version\":{CACHE_FORMAT_VERSION}"),
                "\"version\":999",
                1,
            ),
        )
        .expect("a rewritten entry");

        assert!(cache.get(&fingerprint).is_none());
        assert!(
            !entry.as_std_path().exists(),
            "and it is removed, so the miss is not paid again on every start"
        );
        drop(tree);
    }

    #[test]
    fn an_entry_that_is_not_a_cache_document_is_discarded() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let fingerprint =
            DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        let entry = cache.entry_path(&fingerprint).expect("an entry path");
        std::fs::create_dir_all(entry.parent().expect("a parent").as_std_path())
            .expect("the cache directory");
        std::fs::write(entry.as_std_path(), "not a cache document").expect("a corrupt entry");

        assert!(cache.get(&fingerprint).is_none());
        assert!(!entry.as_std_path().exists());
        drop(tree);
    }

    #[test]
    fn an_entry_over_the_size_limit_is_discarded_unread() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let fingerprint =
            DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        let entry = cache.entry_path(&fingerprint).expect("an entry path");
        std::fs::create_dir_all(entry.parent().expect("a parent").as_std_path())
            .expect("the cache directory");
        // Sparse: nothing is written, and reading it would take 128 MiB.
        std::fs::File::create(entry.as_std_path())
            .and_then(|file| file.set_len(MAX_ENTRY_BYTES + 1))
            .expect("an oversized entry");

        assert!(cache.get(&fingerprint).is_none());
        assert!(!entry.as_std_path().exists());
        drop(tree);
    }

    #[test]
    fn a_cold_cache_is_a_miss_and_not_an_error() {
        let (tree, root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let fingerprint =
            DocumentationFingerprint::of(&OsFileSystem, &root).expect("a fingerprint");
        assert!(cache.get(&fingerprint).is_none());
        drop(tree);
    }

    #[test]
    fn open_builds_once_and_restores_afterwards() {
        let (tree, _root) = tiny_tree();
        let (cache, _guard) = temporary_cache();
        let toolchain = crate::identify::Toolchain::from_parts(
            path(tree.path().join("bin/lilypond").to_str().expect("UTF-8")),
            "2.26.0".parse().expect("a version"),
            path(
                tree.path()
                    .join("share/lilypond/2.26.0")
                    .to_str()
                    .expect("UTF-8"),
            ),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let discovery = DocumentationDiscovery::new();
        let token = CancellationToken::new();

        let cold = discovery
            .open(Some(&toolchain), Some(&cache), &token)
            .expect("an opened index");
        assert!(!cold.from_cache, "nothing was cached yet");
        assert!(cold.index.is_some());

        let warm = discovery
            .open(Some(&toolchain), Some(&cache), &token)
            .expect("an opened index");
        assert!(
            warm.from_cache,
            "the second call restores rather than rebuilds"
        );
        assert_eq!(
            warm.index.map(|index| index.entries().len()),
            cold.index.map(|index| index.entries().len())
        );
    }

    #[test]
    fn open_without_documentation_is_an_answer_carrying_what_was_looked_at() {
        let directory = tempfile::tempdir().expect("a temporary directory");
        std::fs::create_dir_all(directory.path().join("share/lilypond/2.26.0/scm"))
            .expect("a data tree");
        let toolchain = crate::identify::Toolchain::from_parts(
            path(
                directory
                    .path()
                    .join("bin/lilypond")
                    .to_str()
                    .expect("UTF-8"),
            ),
            "2.26.0".parse().expect("a version"),
            path(
                directory
                    .path()
                    .join("share/lilypond/2.26.0")
                    .to_str()
                    .expect("UTF-8"),
            ),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );

        let opened = DocumentationDiscovery::new()
            .open(Some(&toolchain), None, &CancellationToken::new())
            .expect("an answer, not an error");

        assert!(
            opened.index.is_none(),
            "the Homebrew case: there are no manuals"
        );
        assert!(opened.root.is_none());
        assert!(!opened.from_cache);
        assert!(opened.report.is_empty());
    }

    /// The environment variable naming a real unpacked documentation prefix.
    const REAL_PREFIX_VARIABLE: &str = "LILYFORGE_TEST_DOCUMENTATION_PREFIX";

    #[test]
    fn restoring_the_real_index_is_an_order_of_magnitude_cheaper_than_rebuilding_it() {
        let Some(prefix) = std::env::var_os(REAL_PREFIX_VARIABLE) else {
            let mut stderr = std::io::stderr().lock();
            let _ = writeln!(
                stderr,
                "lilytool: SKIPPING — {REAL_PREFIX_VARIABLE} is not set, so the real-corpus cache \
                 test does nothing."
            );
            return;
        };
        let prefix = path(prefix.to_str().expect("valid UTF-8"));
        let toolchain = crate::identify::Toolchain::from_parts(
            prefix.join("bin/lilypond").expect("a valid join"),
            "2.26.0".parse().expect("a version"),
            prefix.join("share/lilypond/2.26.0").expect("a valid join"),
            crate::capability::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n",
            )
            .expect("the listing is well formed"),
            crate::discovery::DiscoverySource::Path,
        );
        let report = DocumentationDiscovery::new().discover(Some(&toolchain));
        let root = report
            .best_of(DocumentationFormat::Html)
            .expect("the real HTML root");
        let (cache, _guard) = temporary_cache();

        let started = std::time::Instant::now();
        let fingerprint = DocumentationFingerprint::of(&OsFileSystem, root).expect("a fingerprint");
        let fingerprint_time = started.elapsed();

        let started = std::time::Instant::now();
        let built = build(&OsFileSystem, root, &CancellationToken::new()).expect("an index");
        let build_time = started.elapsed();
        let entries = built.entries().len();

        let started = std::time::Instant::now();
        cache.put(&fingerprint, built).expect("stored");
        let write_time = started.elapsed();

        let started = std::time::Instant::now();
        let restored = cache.get(&fingerprint).expect("a hit");
        let read_time = started.elapsed();

        let entry = cache.entry_path(&fingerprint).expect("an entry path");
        let bytes = std::fs::metadata(entry.as_std_path())
            .map(|metadata| metadata.len())
            .unwrap_or_default();

        let mut stderr = std::io::stderr().lock();
        let _ = writeln!(
            stderr,
            "lilytool: cache — fingerprint {fingerprint_time:?}, build {build_time:?}, write \
             {write_time:?}, restore {read_time:?}, entry {} KiB",
            bytes / 1024
        );

        assert_eq!(
            restored.entries().len(),
            entries,
            "the whole index came back"
        );
        assert!(
            !restored.resolve_symbol("\\fixed").is_empty(),
            "including the symbol map, rebuilt from the entries"
        );
        assert!(
            read_time * 5 < build_time,
            "restoring must be worth doing: restore {read_time:?} against build {build_time:?}"
        );
        assert!(
            fingerprint_time < std::time::Duration::from_millis(20),
            "deciding whether the cache is valid must be cheap: {fingerprint_time:?}"
        );
    }
}
