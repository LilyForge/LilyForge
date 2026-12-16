// SPDX-License-Identifier: MIT OR Apache-2.0

//! The capability cache: one file per binary, keyed on what the binary is.
//!
//! # Why there is a cache at all
//!
//! Probing costs two process spawns, about 150 ms on a warm machine. Once is nothing; once per
//! editor start, per language-server restart and per CLI invocation is a tax on every interaction
//! for an answer that changes only when LilyPond is reinstalled.
//!
//! # Why it cannot go stale
//!
//! The key is the binary's **path, size and modification time**, all three. Upgrading LilyPond
//! changes at least two of them, a rebuild from source changes all three, and a second installation
//! at a different path is simply a different key. A mismatch on any component is a miss, and a miss
//! re-probes. There is no time-based expiry, because time is not what makes the answer wrong.
//!
//! The fingerprint is stored *inside* the file as well as being hashed into its name, and the
//! stored copy is what is compared. The file name is an `FxHash` — fast, not cryptographic, and it
//! does not need to be: a collision makes two binaries want the same file, the stored fingerprint
//! disagrees with the one being looked up, and the result is a re-probe. A collision costs 150 ms,
//! not a wrong answer.
//!
//! # Why a corrupt entry is not an error
//!
//! Everything in the cache is regenerable by definition. A truncated file — a machine that lost
//! power mid-write, a synchronisation tool that mangled it, a format from a future LilyForge — is
//! deleted, logged at `warn`, and re-probed. Propagating it as a failure would let a scratch
//! directory stop the application starting, which is a poor trade for a directory whose entire
//! contents can be recreated in a fifth of a second.

use std::hash::{Hash as _, Hasher as _};

use lilycore::config::write_atomic;
use lilycore::vfs::{FileKind, FileSystem, VfsPath};

use crate::error::{CacheProblem, Result, ToolError};
use crate::identify::ProbedFacts;

/// The subdirectory of the platform cache directory this cache lives in.
///
/// Named rather than writing entries at the top level, so that `lilyforge toolchain refresh` can
/// clear the capability cache without touching the artifact cache `lilybuild` puts beside it.
pub const CACHE_SUBDIRECTORY: &str = "toolchain";

/// The format version written into every entry.
///
/// Bumped whenever [`ProbedFacts`]' serialised shape changes. An entry with any other value is
/// treated exactly as a corrupt one: deleted and re-probed. That is what makes the shape free to
/// change without a migration — the data is a measurement, and re-measuring is cheap.
const CACHE_FORMAT_VERSION: u32 = 1;

/// What a binary is, for the purpose of deciding whether a cached probe still describes it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BinaryFingerprint {
    /// The binary's path, as a string so that the cache document does not depend on
    /// `lilycore`'s `serde` feature being enabled.
    path: String,
    /// Its size in bytes.
    size_bytes: u64,
    /// Its modification time in nanoseconds since the Unix epoch, or `None` where the platform
    /// does not report one — in which case path and size alone carry the key, and the cache is
    /// correspondingly weaker. Said rather than hidden.
    modified_unix_ns: Option<u64>,
}

impl BinaryFingerprint {
    /// Fingerprint the file at `binary`.
    ///
    /// Takes the filesystem as a parameter so that the whole of discovery, including this, can be
    /// exercised against a [`MemoryFileSystem`](lilycore::vfs::MemoryFileSystem).
    ///
    /// # Errors
    ///
    /// [`ToolError::Core`] if the path cannot be stat-ed, and
    /// [`ToolError::Refused`] if it is a directory rather than a file.
    pub fn of(filesystem: &dyn FileSystem, binary: &VfsPath) -> Result<Self> {
        let metadata = filesystem.metadata(binary)?;
        if metadata.kind == FileKind::Directory {
            return Err(ToolError::Refused {
                path: binary.clone(),
                reason: crate::error::RefusalReason::IsDirectory,
            });
        }

        Ok(Self {
            path: binary.as_str().to_owned(),
            size_bytes: metadata.len,
            modified_unix_ns: metadata.modified.and_then(|modified| {
                modified
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .and_then(|since| u64::try_from(since.as_nanos()).ok())
            }),
        })
    }

    /// The binary's path.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The binary's size in bytes.
    #[must_use]
    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    /// The binary's modification time, in nanoseconds since the Unix epoch.
    #[must_use]
    pub const fn modified_unix_ns(&self) -> Option<u64> {
        self.modified_unix_ns
    }

    /// The file name this fingerprint's entry is stored under.
    fn entry_file_name(&self) -> String {
        let mut hasher = rustc_hash::FxHasher::default();
        self.path.hash(&mut hasher);
        format!("{:016x}.json", hasher.finish())
    }
}

/// One entry, as it is written to disk.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct CacheDocument {
    /// See [`CACHE_FORMAT_VERSION`].
    version: u32,
    /// Everything the probe established. Its capabilities carry the fingerprint and the timestamp.
    facts: ProbedFacts,
}

/// A directory of cached capability probes.
///
/// Not internally synchronised and does not need to be: every write is atomic — a temporary file in
/// the same directory, then a rename — so two processes probing the same binary at the same time
/// produce two identical documents and one of them wins. See
/// [`lilycore::config::write_atomic`].
#[derive(Debug, Clone)]
pub struct CapabilityCache {
    directory: VfsPath,
}

impl CapabilityCache {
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
    pub fn entry_path(&self, fingerprint: &BinaryFingerprint) -> Result<VfsPath> {
        Ok(self.directory.join(fingerprint.entry_file_name())?)
    }

    /// The cached facts for `fingerprint`, if there are any that still describe it.
    ///
    /// Never fails. A missing entry, an unreadable one, one written by a different format version
    /// and one whose stored fingerprint disagrees are all simply misses; the last three are logged
    /// at `warn` and the file is removed, so that a corrupt entry is repaired rather than
    /// re-encountered on every start.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    #[must_use]
    pub fn get(&self, fingerprint: &BinaryFingerprint) -> Option<ProbedFacts> {
        let path = self.entry_path(fingerprint).ok()?;

        // A read failure is overwhelmingly "not there", which is the normal case on a cold cache
        // and not worth a log line.
        let Ok(text) = std::fs::read_to_string(path.as_std_path()) else {
            return None;
        };

        let document: CacheDocument = match serde_json::from_str(&text) {
            Ok(document) => document,
            Err(error) => {
                tracing::warn!(
                    entry = %path,
                    %error,
                    "discarding a capability cache entry that is not a cache document"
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
                "discarding a capability cache entry written by another format version"
            );
            Self::discard(&path);
            return None;
        }

        if document.facts.capabilities.fingerprint() != Some(fingerprint) {
            // The binary changed under a name we had already probed, or two paths hashed together.
            // Either way the stored answer is not about the binary being asked about.
            tracing::debug!(
                entry = %path,
                binary = fingerprint.path(),
                "capability cache miss: the binary has changed since it was probed"
            );
            Self::discard(&path);
            return None;
        }

        tracing::debug!(entry = %path, binary = fingerprint.path(), "capability cache hit");
        Some(document.facts)
    }

    /// Store `facts`, whose capabilities must carry the fingerprint of the binary they describe.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] if the entry cannot be serialised or written, and if `facts` has no
    /// fingerprint — an unfingerprinted probe has no key and storing it would produce an entry
    /// nothing could ever match.
    pub fn put(&self, facts: &ProbedFacts) -> Result<()> {
        let Some(fingerprint) = facts.capabilities.fingerprint() else {
            return Err(ToolError::Cache {
                path: self.directory.clone(),
                reason: CacheProblem::NotWritable,
            });
        };
        let path = self.entry_path(fingerprint)?;

        let document = CacheDocument {
            version: CACHE_FORMAT_VERSION,
            facts: facts.clone(),
        };
        let text = serde_json::to_string(&document).map_err(|_| ToolError::Cache {
            path: path.clone(),
            reason: CacheProblem::Malformed,
        })?;

        write_atomic(&path, &text).map_err(|error| {
            tracing::warn!(entry = %path, %error, "cannot write the capability cache entry");
            ToolError::Cache {
                path,
                reason: CacheProblem::NotWritable,
            }
        })
    }

    /// Remove `fingerprint`'s entry if it exists.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] if the entry exists and cannot be removed.
    pub fn invalidate(&self, fingerprint: &BinaryFingerprint) -> Result<()> {
        let path = self.entry_path(fingerprint)?;
        match std::fs::remove_file(path.as_std_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(ToolError::Cache {
                path,
                reason: CacheProblem::NotWritable,
            }),
        }
    }

    /// Remove every entry, leaving the directory in place.
    ///
    /// What `lilyforge toolchain refresh` does before re-probing. Only files this cache writes are
    /// removed — entries are named `<16 hex digits>.json` — so a directory that has acquired
    /// something else keeps it.
    ///
    /// # Errors
    ///
    /// [`ToolError::Cache`] if the directory exists and cannot be listed. A file that cannot be
    /// removed is logged at `warn` and skipped: clearing most of a regenerable cache is better than
    /// clearing none of it.
    pub fn clear(&self) -> Result<usize> {
        let entries = match std::fs::read_dir(self.directory.as_std_path()) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(0),
            Err(_) => {
                return Err(ToolError::Cache {
                    path: self.directory.clone(),
                    reason: CacheProblem::Unreadable,
                })
            }
        };

        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !is_entry_file_name(name) {
                continue;
            }
            match std::fs::remove_file(entry.path()) {
                Ok(()) => removed += 1,
                Err(error) => {
                    tracing::warn!(entry = name, %error, "cannot remove a capability cache entry");
                }
            }
        }
        Ok(removed)
    }

    /// Remove a file that turned out to be unusable, without letting the removal fail anything.
    fn discard(path: &VfsPath) {
        if let Err(error) = std::fs::remove_file(path.as_std_path()) {
            tracing::warn!(entry = %path, %error, "cannot remove an unusable capability cache entry");
        }
    }
}

/// Whether `name` has the shape this cache writes: sixteen hexadecimal digits and `.json`.
fn is_entry_file_name(name: &str) -> bool {
    match name.strip_suffix(".json") {
        Some(stem) => stem.len() == 16 && stem.bytes().all(|byte| byte.is_ascii_hexdigit()),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::MemoryFileSystem;

    use crate::capability::Capabilities;
    use crate::identify::{IdentificationChannel, LilyPondVersion};

    use super::*;

    const LISTING: &str =
        "Options supported by `ly:set-option':\n  crop (#f)  Generate cropped output.\n";

    fn path(text: &str) -> VfsPath {
        VfsPath::new(text).expect("the test path is absolute")
    }

    /// A cache in a temporary directory, plus the guard that removes it.
    fn temporary_cache() -> (CapabilityCache, tempfile::TempDir) {
        let directory = tempfile::tempdir().expect("a temporary directory");
        let root = path(directory.path().to_str().expect("a UTF-8 temporary path"));
        (
            CapabilityCache::new(root.join("toolchain").unwrap()),
            directory,
        )
    }

    fn fingerprint(binary: &str, contents: &str) -> BinaryFingerprint {
        let filesystem = MemoryFileSystem::new();
        filesystem.insert_str(path(binary), contents);
        BinaryFingerprint::of(&filesystem, &path(binary)).expect("the file exists")
    }

    fn facts(fingerprint: Option<BinaryFingerprint>) -> ProbedFacts {
        let capabilities =
            Capabilities::from_option_help(LISTING).expect("the listing is well formed");
        ProbedFacts {
            version: LilyPondVersion::new(2, 26, 0),
            guile_version: Some("3.0.11".to_owned()),
            datadir: "/opt/lily".to_owned(),
            identified_via: IdentificationChannel::Scheme,
            capabilities: match fingerprint {
                Some(fingerprint) => capabilities.probed_from(fingerprint),
                None => capabilities,
            },
        }
    }

    #[test]
    fn a_stored_entry_is_read_back() {
        let (cache, _guard) = temporary_cache();
        let key = fingerprint("/usr/bin/lilypond", "binary contents");
        let stored = facts(Some(key.clone()));

        cache.put(&stored).unwrap();
        assert_eq!(cache.get(&key), Some(stored));
    }

    #[test]
    fn a_binary_that_changed_size_is_a_miss() {
        let (cache, _guard) = temporary_cache();
        let before = fingerprint("/usr/bin/lilypond", "the old binary");
        cache.put(&facts(Some(before))).unwrap();

        // Same path, different contents: the fingerprint no longer matches.
        let after = fingerprint("/usr/bin/lilypond", "the new binary, which is longer");
        assert_eq!(cache.get(&after), None);
    }

    #[test]
    fn a_missing_entry_is_a_miss_and_not_a_failure() {
        let (cache, _guard) = temporary_cache();
        assert_eq!(cache.get(&fingerprint("/usr/bin/lilypond", "x")), None);
    }

    #[test]
    fn a_corrupt_entry_is_discarded_and_re_probed() {
        let (cache, _guard) = temporary_cache();
        let key = fingerprint("/usr/bin/lilypond", "binary contents");
        cache.put(&facts(Some(key.clone()))).unwrap();

        let entry = cache.entry_path(&key).unwrap();
        std::fs::write(entry.as_std_path(), "{ this is not a cache document").unwrap();

        assert_eq!(cache.get(&key), None);
        // Repaired rather than left to be re-encountered on every start.
        assert!(!entry.as_std_path().exists());
    }

    #[test]
    fn an_entry_from_another_format_version_is_discarded() {
        let (cache, _guard) = temporary_cache();
        let key = fingerprint("/usr/bin/lilypond", "binary contents");
        cache.put(&facts(Some(key.clone()))).unwrap();

        let entry = cache.entry_path(&key).unwrap();
        let text = std::fs::read_to_string(entry.as_std_path()).unwrap();
        let bumped = text.replace(
            &format!("\"version\":{CACHE_FORMAT_VERSION}"),
            "\"version\":9999",
        );
        assert_ne!(
            bumped, text,
            "the version field was not where it was expected"
        );
        std::fs::write(entry.as_std_path(), bumped).unwrap();

        assert_eq!(cache.get(&key), None);
        assert!(!entry.as_std_path().exists());
    }

    #[test]
    fn facts_without_a_fingerprint_are_refused_rather_than_stored_unmatchably() {
        let (cache, _guard) = temporary_cache();
        assert!(cache.put(&facts(None)).is_err());
    }

    #[test]
    fn clearing_removes_our_entries_and_leaves_anything_else() {
        let (cache, _guard) = temporary_cache();
        cache
            .put(&facts(Some(fingerprint("/usr/bin/lilypond", "one"))))
            .unwrap();
        cache
            .put(&facts(Some(fingerprint("/usr/local/bin/lilypond", "two"))))
            .unwrap();

        let stranger = cache.directory().join("README.txt").unwrap();
        std::fs::write(stranger.as_std_path(), "not ours").unwrap();

        assert_eq!(cache.clear().unwrap(), 2);
        assert!(stranger.as_std_path().exists());
    }

    #[test]
    fn clearing_a_cache_that_was_never_written_is_not_a_failure() {
        let (cache, _guard) = temporary_cache();
        assert_eq!(cache.clear().unwrap(), 0);
    }

    #[test]
    fn invalidating_a_missing_entry_is_not_a_failure() {
        let (cache, _guard) = temporary_cache();
        cache
            .invalidate(&fingerprint("/usr/bin/lilypond", "x"))
            .unwrap();
    }

    #[test]
    fn two_paths_get_two_entries() {
        let one = fingerprint("/usr/bin/lilypond", "same contents");
        let two = fingerprint("/usr/local/bin/lilypond", "same contents");
        assert_ne!(one.entry_file_name(), two.entry_file_name());
    }

    #[test]
    fn entry_file_names_are_recognised_and_strangers_are_not() {
        assert!(is_entry_file_name("0123456789abcdef.json"));
        assert!(!is_entry_file_name("0123456789abcde.json"));
        assert!(!is_entry_file_name("0123456789abcdefg.json"));
        assert!(!is_entry_file_name("README.txt"));
        assert!(!is_entry_file_name("0123456789abcdef.toml"));
    }
}
