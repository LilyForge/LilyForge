// SPDX-License-Identifier: MIT OR Apache-2.0

//! The content-addressed artifact cache — [`BuildCacheKey`] and [`ArtifactStore`].
//!
//! # Why the on-disk format is hand-written rather than `#[derive(Serialize, Deserialize)]` on the
//! runtime types
//!
//! [`crate::outcome::BuildOutcome`] derives `Serialize` only, never `Deserialize` — deliberately,
//! per its own field documentation: a [`lilycore::id::FileId`] is meaningless outside the
//! [`lilycore::vfs::Vfs`] that minted it, so a `BuildOutcome` read back from a different process (or
//! even a later call in the same one) cannot honestly reuse the `FileId`s it was serialised with.
//! This module's `Stored*` types therefore carry a **path**, not a `FileId`, wherever the runtime
//! type carries the latter, and [`ArtifactStore::get`] re-mints real `FileId`s against the caller's
//! own `Vfs` when it reads an entry back — the same technique `crate::parse` and
//! `crate::pointclick::TexteditUri::to_span` already use for the same reason.
//!
//! A cache hit's [`BuildOutcome::phases`] and [`BuildOutcome::log`] are empty: both describe a
//! process that ran, and a hit is defined by no process running. This is not a fidelity loss to
//! apologise for — it is the honest shape of "nothing was spawned".

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher as _};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lilycore::diagnostic::{
    Diagnostic, DiagnosticCode, DiagnosticSource, DiagnosticTag, RelatedSpan, Severity,
};
use lilycore::id::FileId;
use lilycore::span::{Span, TextRange, TextSize};
use lilycore::vfs::{OsFileSystem, Vfs, VfsPath};
use lilyproject::model::ProjectFileId;
use lilytool::BinaryFingerprint;
use rustc_hash::FxHasher;
use serde::{Deserialize, Serialize};

use crate::artifact::{Artifact, ArtifactKind};
use crate::cmdline::CommandLine;
use crate::error::{BuildError, Result};
use crate::outcome::{BuildOutcome, BuildStatus, Invocation, RawLog};
use crate::parse::BuildMeta;
use crate::pointclick::{SourceMap, SourceMapEntry, SvgRegion};
use crate::request::{BuildRequest, DOptionValue};

/// Written into every entry; bumped when the on-disk shape changes. An entry with any other value
/// is treated exactly as a corrupt one — deleted and rebuilt — mirroring `lilytool::cache`'s
/// established policy for its own capability cache: one policy for both caches, not a second one
/// invented here.
///
/// # Why `2`: an eviction, not a shape change
///
/// The stored shape is unchanged. Every entry written before `artifact::page_number` learned the
/// SVG backend's own per-page file naming recorded a **successful build with zero artifacts** for
/// any score longer than one page, and nothing about a cache key would ever have changed to
/// dislodge one: the same source, profile and toolchain hash to the same key, so a hit would keep
/// serving that empty artifact list — and the IDE's preview would keep reporting a perfectly good
/// build as having no score output — until the score itself was edited. Bumping this is the one
/// mechanism this crate already has for "these entries record something that is not true any
/// more", and its cost is one rebuild per cached target.
///
/// # Why `3`: the same eviction, for MIDI
///
/// `artifact::confirm` began discovering MIDI files without this being bumped, so every entry
/// written before then records a score with a `\midi` block as having written no MIDI file, and
/// keeps being served as a hit: the playback panel then finds no build to play until the score is
/// edited. Observed on a real two-page score whose cached entry held only its two pages.
const FORMAT_VERSION: u32 = 3;

/// A cache key: opaque, hashable, and stable across processes and platforms.
///
/// Rendered as 64 lowercase hexadecimal characters — a BLAKE3 digest — which is also its on-disk
/// directory name, so a key is directly a filesystem path segment on every supported platform
/// without further escaping.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BuildCacheKey(String);

impl std::fmt::Display for BuildCacheKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl BuildCacheKey {
    /// Compute the cache key for `req`, whose `cmdline` has already been validated against its
    /// toolchain — see the module documentation for why `cmdline` travels alongside `req` rather
    /// than being rebuilt here.
    ///
    /// Hashes, in order: every file in `req.unit`'s compilation unit, **sorted by
    /// [`ProjectFileId`]** rather than traversal order (so that two walks of the same include graph
    /// always agree), each contributing its resolved path and a content hash of its current bytes;
    /// the settings file a `-dinclude-settings` build loads, with every file it `\include`s (see
    /// `hash_settings`); the toolchain's [`BinaryFingerprint`] (not merely its version — two
    /// installations claiming the same version can differ) and version string; and `cmdline`'s own
    /// [`CommandLine::fingerprint`]. Content, not mtimes, and the validated command line's own
    /// fingerprint, not a re-hash of the raw argument text.
    ///
    /// **Blocks** reading every file in the compilation unit (contract AC-5) — the same I/O a build
    /// would have to do regardless, done here first so a hit can skip everything after it.
    ///
    /// # Errors
    ///
    /// [`BuildError::Io`] if a file the unit claims cannot be read. [`BuildError::Tool`] if the
    /// toolchain binary cannot be fingerprinted.
    pub fn compute(req: &BuildRequest, cmdline: &CommandLine) -> Result<Self> {
        let mut files: Vec<ProjectFileId> = req.unit.files.clone();
        files.sort_unstable();

        let mut hasher = blake3::Hasher::new();
        hasher.update(b"lilybuild.BuildCacheKey.v1");

        for file in files {
            let path = req.paths.get(&file).ok_or(BuildError::Validation(vec![
                crate::error::ValidationError::EntryPathUnresolved,
            ]))?;
            hasher.update(&[0]);
            hasher.update(path.as_str().as_bytes());
            let bytes = std::fs::read(path.as_std_path()).map_err(BuildError::Io)?;
            hasher.update(&[0]);
            hasher.update(blake3::hash(&bytes).as_bytes());
        }
        if let Some(DOptionValue::String(settings)) = req.profile.option("include-settings") {
            hash_settings(&mut hasher, std::path::Path::new(settings));
        }

        let fingerprint = BinaryFingerprint::of(&OsFileSystem, req.toolchain.binary())?;
        hasher.update(&[0]);
        hasher.update(&fold_to_u64(&fingerprint).to_le_bytes());
        hasher.update(&[0]);
        hasher.update(req.toolchain.version().to_string().as_bytes());
        hasher.update(&[0]);
        hasher.update(&cmdline.fingerprint().to_le_bytes());

        Ok(Self(hasher.finalize().to_hex().to_string()))
    }

    /// The key's canonical string form — also its entry directory's name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Hash the settings file at `path` and every file it `\include`s by a quoted path on a line of
/// its own — the shape of every settings file LilyForge writes (`lilyplay::expressive::
/// settings_including`), one level deep.
///
/// The command line names the settings file only by its path, and the path of the performer, the
/// expressive interpretation or the probe does not change when LilyForge's copy of it does. Without
/// its content in the key, an entry built with an older copy stays a hit: a build keeps serving
/// the MIDI file and trace the old interpretation wrote until the score itself is edited.
///
/// A file that cannot be read hashes as absent rather than failing the key: whether that fails the
/// build is LilyPond's to say, and an absent file is exactly what the build will see.
fn hash_settings(hasher: &mut blake3::Hasher, path: &std::path::Path) {
    let hash_file = |hasher: &mut blake3::Hasher, path: &std::path::Path| {
        let bytes = std::fs::read(path).ok();
        hasher.update(&[0]);
        hasher.update(path.as_os_str().as_encoded_bytes());
        match &bytes {
            Some(bytes) => {
                hasher.update(&[0]);
                hasher.update(blake3::hash(bytes).as_bytes());
            }
            None => {
                hasher.update(&[1]);
            }
        }
        bytes
    };
    let Some(bytes) = hash_file(hasher, path) else {
        return;
    };
    for included in String::from_utf8_lossy(&bytes)
        .lines()
        .filter_map(included_path)
    {
        let included = std::path::Path::new(&included);
        let resolved = match path.parent() {
            Some(directory) if included.is_relative() => directory.join(included),
            _ => included.to_path_buf(),
        };
        hash_file(hasher, &resolved);
    }
}

/// The path of a line `\include "…"`, unquoted as LilyPond unquotes a string: `\\` and `\"` are
/// a backslash and a quote.
fn included_path(line: &str) -> Option<String> {
    let mut rest = line
        .trim_start()
        .strip_prefix("\\include")?
        .trim_start()
        .strip_prefix('"')?
        .chars();
    let mut path = String::new();
    while let Some(c) = rest.next() {
        match c {
            '"' => return Some(path),
            '\\' => path.push(rest.next()?),
            c => path.push(c),
        }
    }
    None
}

/// Fold a [`Hash`] value into a `u64` with a fast, non-cryptographic hasher.
///
/// Used only for [`BinaryFingerprint`], which is not itself hashable into a `blake3::Hasher`
/// directly; folding it through `FxHasher` first — the same hasher `lilyproject`'s own
/// [`BuildRequest::content_hash`](crate::request::BuildRequest::content_hash) uses for the same
/// purpose — is cheaper than reimplementing its field layout here and just as sufficient, since the
/// fold's output is itself fed into a real content hash immediately afterward.
fn fold_to_u64<T: Hash>(value: &T) -> u64 {
    let mut hasher = FxHasher::default();
    value.hash(&mut hasher);
    hasher.finish()
}

/// A cached build's result, returned by both a cache hit and a fresh [`ArtifactStore::put`].
#[derive(Debug, Clone)]
pub struct CachedOutcome {
    /// The outcome, as if the build had just run. See the module documentation for what a hit does
    /// **not** reconstruct (`phases`, `log`) and why.
    pub outcome: BuildOutcome,
    /// The source map, computed once and stored once — never recomputed on a hit.
    pub source_map: SourceMap,
    /// When this entry was written.
    pub cached_at: SystemTime,
}

/// How much a cache is allowed to hold before [`ArtifactStore::gc`] evicts entries.
///
/// Either bound, both, or neither may be set; `gc` with an entirely empty quota removes nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct CacheQuota {
    /// Evict least-recently-used entries until the store's total size is at or under this many
    /// bytes.
    pub max_bytes: Option<u64>,
    /// Evict any entry not accessed within this long, regardless of size.
    pub max_age: Option<Duration>,
}

/// What one [`ArtifactStore::gc`] call did.
#[derive(Debug, Clone, Copy, Default, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct GcReport {
    /// How many entries were removed.
    pub evicted: usize,
    /// How many bytes were reclaimed.
    pub reclaimed_bytes: u64,
    /// How many entries remain.
    pub remaining: usize,
}

/// A snapshot of the cache's contents and this [`ArtifactStore`] handle's own hit/miss counters.
///
/// The counters are **per-handle, not durably cross-process**: they count `get` calls made through
/// this value (and its clones, which share them) since it was constructed, not since the store was
/// first created on disk. A CLI invocation lives exactly as long as the handle it constructs, so
/// for `lilyforge build cache list` this is the number a user actually wants — "how did *this run*
/// do" — and persisting a durable counter across processes would need its own locking machinery for
/// a number nobody needs to survive a restart. Recorded here as a scope decision, not an oversight.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct CacheStats {
    /// How many entries are currently stored.
    pub entries: usize,
    /// Their total size in bytes.
    pub total_bytes: u64,
    /// Hits since this handle was constructed.
    pub hits: u64,
    /// Misses since this handle was constructed.
    pub misses: u64,
}

/// One entry's on-disk metadata: [`FORMAT_VERSION`], the outcome, and the source map — everything
/// [`ArtifactStore::get`] needs besides the artifact bytes themselves, which live beside this file
/// as plain copies.
#[derive(Debug, Serialize, Deserialize)]
struct StoredEntry {
    format_version: u32,
    status: StoredStatus,
    exit_code: Option<i32>,
    diagnostics: Vec<StoredDiagnostic>,
    artifacts: Vec<StoredArtifact>,
    failed_files: Vec<String>,
    locale_understood: bool,
    lilypond_version: String,
    invocation: StoredInvocation,
    source_map: Vec<StoredSourceMapEntry>,
    cached_at_unix_ms: u128,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
enum StoredStatus {
    Succeeded,
    SucceededWithWarnings,
    Failed,
    TimedOut,
    Cancelled,
}

impl StoredStatus {
    const fn of(status: &BuildStatus) -> Option<Self> {
        Some(match status {
            BuildStatus::Succeeded => Self::Succeeded,
            BuildStatus::SucceededWithWarnings => Self::SucceededWithWarnings,
            BuildStatus::Failed => Self::Failed,
            BuildStatus::TimedOut => Self::TimedOut,
            BuildStatus::Cancelled => Self::Cancelled,
            // A build that did not run at all is never a `put` candidate: there is nothing to
            // cache. The scheduler never calls `put` for one; see `crate::scheduler`.
            BuildStatus::NotRun { .. } => return None,
        })
    }

    const fn into_status(self) -> BuildStatus {
        match self {
            Self::Succeeded => BuildStatus::Succeeded,
            Self::SucceededWithWarnings => BuildStatus::SucceededWithWarnings,
            Self::Failed => BuildStatus::Failed,
            Self::TimedOut => BuildStatus::TimedOut,
            Self::Cancelled => BuildStatus::Cancelled,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredSpan {
    file: String,
    start: u32,
    end: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredRelated {
    span: StoredSpan,
    message: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredDiagnostic {
    /// [`Severity::to_lsp`]'s number — unconditional, `const`, and already this crate's contract
    /// with the wider ecosystem for representing a severity as an integer.
    severity: u8,
    /// [`DiagnosticCode`]'s own `Display`/`FromStr`, e.g. `"LB0000"` — both unconditional, so this
    /// needs none of `lilycore`'s optional `serde` derives.
    code: String,
    message: String,
    primary: StoredSpan,
    related: Vec<StoredRelated>,
    /// `DiagnosticSource::LilyBuild`'s version, empty for any other variant. Every diagnostic that
    /// reaches this cache came from `crate::parse::parse_output` or `BuildStatus::derive`, both of
    /// which only ever construct `DiagnosticSource::LilyBuild`; the other six variants are
    /// preserved defensively (as `component`) rather than assumed impossible.
    source_component: String,
    lilypond_version: Option<String>,
    /// [`DiagnosticTag::to_lsp`]'s numbers.
    tags: Vec<u8>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredArtifactKind {
    tag: String,
    page: Option<u32>,
}

impl StoredArtifactKind {
    fn of(kind: &ArtifactKind) -> Self {
        match kind {
            ArtifactKind::Score => Self {
                tag: "score".to_owned(),
                page: None,
            },
            ArtifactKind::Cropped => Self {
                tag: "cropped".to_owned(),
                page: None,
            },
            ArtifactKind::Preview => Self {
                tag: "preview".to_owned(),
                page: None,
            },
            ArtifactKind::Page(n) => Self {
                tag: "page".to_owned(),
                page: Some(*n),
            },
            ArtifactKind::Log => Self {
                tag: "log".to_owned(),
                page: None,
            },
            ArtifactKind::Midi => Self {
                tag: "midi".to_owned(),
                page: None,
            },
            ArtifactKind::Manifest => Self {
                tag: "manifest".to_owned(),
                page: None,
            },
            ArtifactKind::Trace => Self {
                tag: "trace".to_owned(),
                page: None,
            },
            ArtifactKind::Performance => Self {
                tag: "performance".to_owned(),
                page: None,
            },
            ArtifactKind::Other => Self {
                tag: "other".to_owned(),
                page: None,
            },
        }
    }

    fn into_kind(self) -> ArtifactKind {
        match (self.tag.as_str(), self.page) {
            ("score", _) => ArtifactKind::Score,
            ("cropped", _) => ArtifactKind::Cropped,
            ("preview", _) => ArtifactKind::Preview,
            ("page", Some(n)) => ArtifactKind::Page(n),
            ("log", _) => ArtifactKind::Log,
            ("midi", _) => ArtifactKind::Midi,
            ("manifest", _) => ArtifactKind::Manifest,
            ("trace", _) => ArtifactKind::Trace,
            ("performance", _) => ArtifactKind::Performance,
            _ => ArtifactKind::Other,
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredArtifact {
    /// The file name only; the entry's own directory supplies the rest of the path, since these
    /// files live beside `meta.json`, copied there by [`ArtifactStore::put`].
    file_name: String,
    kind: StoredArtifactKind,
    format: String,
    size: u64,
    fingerprint: BinaryFingerprint,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredInvocation {
    binary: String,
    binary_version: String,
    argv: Vec<String>,
    cwd: String,
    env: Vec<(String, String)>,
    locale: String,
    locale_confirmed: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredSourceMapEntry {
    span: StoredSpan,
    artifact_index: usize,
    element_index: usize,
}

/// A directory of cached builds, content-addressed by [`BuildCacheKey`].
///
/// Not internally synchronised, and does not need to be: every write lands in a private temporary
/// directory first and is made visible with one `rename`, so a reader never observes a half-written
/// entry and two writers racing on the same key simply agree (content-addressed: the loser's
/// temporary directory is discarded, not merged). Cheap to [`Clone`]; clones share the same on-disk
/// directory and the same hit/miss counters.
#[derive(Debug, Clone)]
pub struct ArtifactStore {
    directory: VfsPath,
    hits: Arc<AtomicU64>,
    misses: Arc<AtomicU64>,
}

impl ArtifactStore {
    /// A store rooted at `directory` directly.
    #[must_use]
    pub fn new(directory: VfsPath) -> Self {
        Self {
            directory,
            hits: Arc::new(AtomicU64::new(0)),
            misses: Arc::new(AtomicU64::new(0)),
        }
    }

    /// A store under the platform cache directory, in an `artifacts` subdirectory beside
    /// `lilytool`'s `toolchain` capability cache (`lilytool::cache::CACHE_SUBDIRECTORY`).
    ///
    /// # Errors
    ///
    /// [`BuildError::Core`] if the subdirectory path cannot be formed.
    pub fn under(cache_dir: &VfsPath) -> Result<Self> {
        Ok(Self::new(
            cache_dir.join("artifacts").map_err(BuildError::Core)?,
        ))
    }

    /// Where entries are written.
    #[must_use]
    pub const fn directory(&self) -> &VfsPath {
        &self.directory
    }

    fn entry_dir(&self, key: &BuildCacheKey) -> VfsPath {
        // `BuildCacheKey`'s own contract (its documentation) is that its string form is already a
        // valid, unescaped path segment on every platform, so this cannot fail; a fallback to the
        // store root would silently collide every key, which is worse than the truth that this
        // `unwrap_or_else` can only be reached by a `VfsPath` defect elsewhere.
        self.directory
            .join(key.as_str())
            .unwrap_or_else(|_| self.directory.clone())
    }

    /// The stored outcome for `key`, if there is one — a cache hit.
    ///
    /// # Why `vfs: &mut Vfs`
    ///
    /// Not `get(&self, key: &BuildCacheKey) -> Option<CachedOutcome>`: a stored diagnostic's and a
    /// stored source-map entry's span each name a file by **path**, not by `FileId` (see the module
    /// documentation for why), so restoring either into a real [`Span`] needs to intern that path
    /// into the caller's own `Vfs` — the same reason [`crate::pointclick::TexteditUri::to_span`]
    /// takes `&mut Vfs` rather than `&Vfs`.
    ///
    /// Only a build that succeeded is answered from the store. One that failed or timed out may owe
    /// that to something the key does not hash, such as a program `LilyPond` could not find on
    /// `PATH`, so it is a miss: the build runs again and [`ArtifactStore::put`] replaces the entry.
    ///
    /// Never fails: a missing entry, one from another format version, and one that fails to parse
    /// are all a plain miss, the last two logged at `warn` and the entry removed — the same policy
    /// `lilytool::cache::CapabilityCache::get` already established: a corrupt cache entry is
    /// deleted and rebuilt, never a failure.
    ///
    /// **Blocks** on filesystem I/O (contract AC-5).
    #[must_use]
    pub fn get(&self, key: &BuildCacheKey, vfs: &mut Vfs) -> Option<CachedOutcome> {
        let cached = self.read(key, vfs)?;
        let entry_dir = self.entry_dir(key);
        if !matches!(
            cached.outcome.status,
            BuildStatus::Succeeded | BuildStatus::SucceededWithWarnings
        ) {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }
        touch(&entry_dir);
        self.hits.fetch_add(1, Ordering::Relaxed);
        tracing::debug!(entry = %entry_dir, "cache hit");
        Some(cached)
    }

    /// The entry stored under `key`, whatever its build came to.
    fn read(&self, key: &BuildCacheKey, vfs: &mut Vfs) -> Option<CachedOutcome> {
        let entry_dir = self.entry_dir(key);
        let Ok(meta_path) = entry_dir.join("meta.json") else {
            return None;
        };

        let Ok(text) = std::fs::read_to_string(meta_path.as_std_path()) else {
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        };

        let stored: StoredEntry = match serde_json::from_str(&text) {
            Ok(stored) => stored,
            Err(error) => {
                tracing::warn!(entry = %entry_dir, %error, "discarding a cache entry that is not a cache document");
                Self::discard(&entry_dir);
                self.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };

        if stored.format_version != FORMAT_VERSION {
            tracing::warn!(
                entry = %entry_dir,
                found = stored.format_version,
                expected = FORMAT_VERSION,
                "discarding a cache entry written by another format version",
            );
            Self::discard(&entry_dir);
            self.misses.fetch_add(1, Ordering::Relaxed);
            return None;
        }

        let outcome = match rehydrate(&entry_dir, stored, vfs) {
            Ok(outcome) => outcome,
            Err(error) => {
                tracing::warn!(entry = %entry_dir, %error, "discarding an unreadable cache entry");
                Self::discard(&entry_dir);
                self.misses.fetch_add(1, Ordering::Relaxed);
                return None;
            }
        };

        Some(outcome)
    }

    /// Store `outcome` (and the source map built from its SVG artifacts) under `key`, copying every
    /// artifact into the entry's own directory.
    ///
    /// Builds into a temporary directory beside the store and renames it into place, so every write
    /// is atomic. If another process already completed the same key first, this process's temporary
    /// directory is discarded rather than racing a directory-overwrite whose semantics differ
    /// across platforms; content-addressing makes the two writers' content equivalent by
    /// construction, so there is nothing to reconcile.
    ///
    /// **Blocks** copying every artifact and writing the metadata file (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`BuildError::Io`] if the temporary directory cannot be created or written, or an artifact
    /// cannot be copied. Never called with [`BuildStatus::NotRun`] — a build that did not run at
    /// all has nothing to cache. A caller that does gets [`BuildError::Cache`] naming the reason.
    pub fn put(
        &self,
        key: &BuildCacheKey,
        outcome: &BuildOutcome,
        vfs: &mut Vfs,
    ) -> Result<CachedOutcome> {
        let Some(status) = StoredStatus::of(&outcome.status) else {
            return Err(BuildError::Cache {
                path: self.directory.clone(),
                reason: "a build that did not run cannot be cached".to_owned(),
            });
        };

        let entry_dir = self.entry_dir(key);
        if entry_dir.as_std_path().is_dir() {
            // Another writer already finished this key. Content-addressed, so its answer is ours.
            if let Some(existing) = self.get(key, vfs) {
                return Ok(existing);
            }
            // A failure kept from an earlier run, which this one replaces.
            Self::discard(&entry_dir);
        }

        let temp_dir = self
            .directory
            .join(format!(".tmp.{}.{}", std::process::id(), next_temp_id()))
            .map_err(BuildError::Core)?;
        std::fs::create_dir_all(temp_dir.as_std_path()).map_err(BuildError::Io)?;

        let outcome_result = self.write_entry(&temp_dir, key, outcome, vfs, status);
        let outcome_result = match outcome_result {
            Ok(value) => value,
            Err(error) => {
                let _ = std::fs::remove_dir_all(temp_dir.as_std_path());
                return Err(error);
            }
        };

        if entry_dir.as_std_path().exists()
            || std::fs::rename(temp_dir.as_std_path(), entry_dir.as_std_path()).is_err()
        {
            // Either a pre-check found the entry already there, or the rename itself failed
            // because a concurrent writer created it between that check and this call — the same
            // race, just caught at a different instant. Both mean the same thing: someone else
            // already finished this key, and content-addressing makes their answer ours too.
            let _ = std::fs::remove_dir_all(temp_dir.as_std_path());
            return self.read(key, vfs).ok_or(BuildError::Cache {
                path: entry_dir,
                reason: "a concurrent writer's entry disappeared before it could be read back"
                    .to_owned(),
            });
        }
        touch(&entry_dir);

        Ok(outcome_result)
    }

    /// Write one entry's files into `temp_dir` and return the [`CachedOutcome`] it represents, with
    /// artifact paths already pointing at their **final** (post-rename) location — the files are
    /// physically in `temp_dir` until [`ArtifactStore::put`] renames it, but the path a caller
    /// receives is the one that will be valid once that rename has happened, which is simpler than
    /// asking every caller to re-resolve paths after a store operation succeeds.
    fn write_entry(
        &self,
        temp_dir: &VfsPath,
        key: &BuildCacheKey,
        outcome: &BuildOutcome,
        vfs: &mut Vfs,
        status: StoredStatus,
    ) -> Result<CachedOutcome> {
        let final_dir = self.entry_dir(key);

        let mut stored_artifacts = Vec::with_capacity(outcome.artifacts.len());
        let mut final_artifacts = Vec::with_capacity(outcome.artifacts.len());
        for artifact in &outcome.artifacts {
            let Some(file_name) = artifact.path.file_name() else {
                continue;
            };
            let dest_temp = temp_dir.join(file_name).map_err(BuildError::Core)?;
            std::fs::copy(artifact.path.as_std_path(), dest_temp.as_std_path())
                .map_err(BuildError::Io)?;
            stored_artifacts.push(StoredArtifact {
                file_name: file_name.to_owned(),
                kind: StoredArtifactKind::of(&artifact.kind),
                format: artifact.format.clone(),
                size: artifact.size,
                fingerprint: artifact.toolchain_fingerprint.clone(),
            });
            final_artifacts.push(Artifact {
                path: final_dir.join(file_name).map_err(BuildError::Core)?,
                kind: artifact.kind.clone(),
                format: artifact.format.clone(),
                size: artifact.size,
                modified: None,
                toolchain_fingerprint: artifact.toolchain_fingerprint.clone(),
            });
        }

        let source_map = SourceMap::build(&outcome.artifacts, vfs).unwrap_or_default();
        let stored_source_map = source_map
            .entries()
            .iter()
            .filter_map(|entry| {
                let path = vfs.path(entry.span.file)?;
                Some(StoredSourceMapEntry {
                    span: StoredSpan {
                        file: path.as_str().to_owned(),
                        start: entry.span.range.start().to_u32(),
                        end: entry.span.range.end().to_u32(),
                    },
                    artifact_index: entry.region.artifact_index,
                    element_index: entry.region.element_index,
                })
            })
            .collect();

        let stored_diagnostics = outcome
            .diagnostics
            .iter()
            .filter_map(|diagnostic| stored_diagnostic(diagnostic, &outcome.files))
            .collect();

        let cached_at = SystemTime::now();
        let entry = StoredEntry {
            format_version: FORMAT_VERSION,
            status,
            exit_code: outcome.exit_code,
            diagnostics: stored_diagnostics,
            artifacts: stored_artifacts,
            failed_files: outcome.meta.failed_files.clone(),
            locale_understood: outcome.meta.locale_understood,
            lilypond_version: outcome.meta.lilypond_version.to_string(),
            invocation: StoredInvocation {
                binary: outcome.invocation.binary.to_string(),
                binary_version: outcome.invocation.binary_version.to_string(),
                argv: outcome.invocation.argv.clone(),
                cwd: outcome.invocation.cwd.to_string(),
                env: outcome.invocation.env.clone(),
                locale: outcome.invocation.locale.clone(),
                locale_confirmed: outcome.invocation.locale_confirmed,
            },
            source_map: stored_source_map,
            cached_at_unix_ms: cached_at
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or_default(),
        };

        let text = serde_json::to_string(&entry).map_err(|_| BuildError::Cache {
            path: temp_dir.clone(),
            reason: "the entry could not be serialised".to_owned(),
        })?;
        let meta_path = temp_dir.join("meta.json").map_err(BuildError::Core)?;
        std::fs::write(meta_path.as_std_path(), text).map_err(BuildError::Io)?;

        // No round trip through JSON needed here: this is the same build whose `outcome` was just
        // handed to us, so its diagnostics already carry valid `FileId`s against the same `vfs` —
        // unlike `ArtifactStore::get`, which reconstructs from a JSON file written by a possibly
        // different process and must re-mint them.
        let cached_outcome = BuildOutcome {
            status: status.into_status(),
            exit_code: outcome.exit_code,
            diagnostics: outcome.diagnostics.clone(),
            files: outcome.files.clone(),
            artifacts: final_artifacts,
            meta: outcome.meta.clone(),
            phases: Vec::new(),
            invocation: outcome.invocation.clone(),
            log: RawLog::default(),
        };

        Ok(CachedOutcome {
            outcome: cached_outcome,
            source_map,
            cached_at,
        })
    }

    /// Remove an unusable entry, without letting the removal itself fail anything.
    fn discard(entry_dir: &VfsPath) {
        if let Err(error) = std::fs::remove_dir_all(entry_dir.as_std_path()) {
            if error.kind() != std::io::ErrorKind::NotFound {
                tracing::warn!(entry = %entry_dir, %error, "cannot remove an unusable cache entry");
            }
        }
    }

    /// Evict least-recently-accessed entries until `quota` is satisfied.
    ///
    /// Age is judged by each entry's `.last-access` marker, touched on every
    /// [`ArtifactStore::get`] hit and on the write that created it — so an entry that has never
    /// been read since it was written ages from its creation, exactly as a freshly written,
    /// never-yet-useful entry should.
    ///
    /// **Blocks**: lists the store directory, stats every entry (contract AC-5).
    ///
    /// # Errors
    ///
    /// [`BuildError::Io`] if the store directory exists and cannot be listed. An individual entry
    /// that cannot be removed is logged at `warn` and skipped: partial cache maintenance is better
    /// than none.
    pub fn gc(&self, quota: &CacheQuota) -> Result<GcReport> {
        let mut entries = self.list_entries()?;
        entries.sort_by_key(|entry| entry.last_access);

        let mut total_bytes: u64 = entries.iter().map(|entry| entry.size).sum();
        let mut evicted = 0usize;
        let mut reclaimed = 0u64;
        let now = SystemTime::now();

        let mut remaining = Vec::with_capacity(entries.len());
        for entry in entries {
            let too_old = quota.max_age.is_some_and(|max_age| {
                now.duration_since(entry.last_access).unwrap_or_default() > max_age
            });
            let over_quota = quota
                .max_bytes
                .is_some_and(|max_bytes| total_bytes > max_bytes);

            if too_old || over_quota {
                Self::discard(&entry.path);
                evicted += 1;
                reclaimed += entry.size;
                total_bytes = total_bytes.saturating_sub(entry.size);
            } else {
                remaining.push(entry);
            }
        }

        Ok(GcReport {
            evicted,
            reclaimed_bytes: reclaimed,
            remaining: remaining.len(),
        })
    }

    /// Remove every entry, leaving the store directory in place.
    ///
    /// # Errors
    ///
    /// [`BuildError::Io`] if the directory exists and cannot be listed.
    pub fn clear(&self) -> Result<usize> {
        let entries = self.list_entries()?;
        let count = entries.len();
        for entry in entries {
            Self::discard(&entry.path);
        }
        Ok(count)
    }

    /// A snapshot of the store's contents and this handle's own hit/miss counters. See
    /// [`CacheStats`]'s own documentation for what "since" means.
    ///
    /// **Blocks**: lists the store directory (contract AC-5).
    #[must_use]
    pub fn stats(&self) -> CacheStats {
        let entries = self.list_entries().unwrap_or_default();
        CacheStats {
            entries: entries.len(),
            total_bytes: entries.iter().map(|entry| entry.size).sum(),
            hits: self.hits.load(Ordering::Relaxed),
            misses: self.misses.load(Ordering::Relaxed),
        }
    }

    fn list_entries(&self) -> Result<Vec<EntryStat>> {
        let read_dir = match std::fs::read_dir(self.directory.as_std_path()) {
            Ok(read_dir) => read_dir,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(BuildError::Io(error)),
        };

        let mut entries = Vec::new();
        for item in read_dir.flatten() {
            let Ok(file_type) = item.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if name.starts_with(".tmp.") {
                continue;
            }
            let Ok(path) = self.directory.join(&name) else {
                continue;
            };
            let size = dir_size(&path);
            let last_access = last_access_of(&path);
            entries.push(EntryStat {
                path,
                size,
                last_access,
            });
        }
        Ok(entries)
    }
}

struct EntryStat {
    path: VfsPath,
    size: u64,
    last_access: SystemTime,
}

/// Touch (or create) `<entry_dir>/.last-access`, the LRU signal [`ArtifactStore::gc`] reads.
fn touch(entry_dir: &VfsPath) {
    let Ok(marker) = entry_dir.join(".last-access") else {
        return;
    };
    if let Ok(file) = std::fs::File::create(marker.as_std_path()) {
        drop(file);
    }
}

/// The modification time of `<entry_dir>/.last-access`, falling back to `meta.json`'s, falling
/// back to the epoch — never a reason to fail listing the store.
fn last_access_of(entry_dir: &VfsPath) -> SystemTime {
    for name in [".last-access", "meta.json"] {
        if let Ok(path) = entry_dir.join(name) {
            if let Ok(metadata) = std::fs::metadata(path.as_std_path()) {
                if let Ok(modified) = metadata.modified() {
                    return modified;
                }
            }
        }
    }
    UNIX_EPOCH
}

/// The total size, in bytes, of every regular file directly inside `dir` (entries are flat; no
/// recursion is needed).
fn dir_size(dir: &VfsPath) -> u64 {
    let Ok(read_dir) = std::fs::read_dir(dir.as_std_path()) else {
        return 0;
    };
    read_dir
        .flatten()
        .filter_map(|item| item.metadata().ok())
        .filter(std::fs::Metadata::is_file)
        .map(|metadata| metadata.len())
        .sum()
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn next_temp_id() -> u64 {
    TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
}

/// Build a [`StoredDiagnostic`], resolving `diagnostic.primary.file` to a path through `files` —
/// the same table `crate::outcome::BuildOutcome::files` already carries. A diagnostic whose file is
/// not in `files` (should not happen: every `FileId` a `BuildOutcome` carries is minted into the
/// same table) is dropped rather than stored with a fabricated path.
fn stored_diagnostic(
    diagnostic: &Diagnostic,
    files: &BTreeMap<FileId, VfsPath>,
) -> Option<StoredDiagnostic> {
    let primary_path = files.get(&diagnostic.primary.file)?;
    let related = diagnostic
        .related
        .iter()
        .filter_map(|related| {
            let path = files.get(&related.span.file)?;
            Some(StoredRelated {
                span: StoredSpan {
                    file: path.as_str().to_owned(),
                    start: related.span.range.start().to_u32(),
                    end: related.span.range.end().to_u32(),
                },
                message: related.message.clone(),
            })
        })
        .collect();

    let (source_component, lilypond_version) = match &diagnostic.source {
        DiagnosticSource::LilyBuild { lilypond_version } => {
            ("lilybuild".to_owned(), Some(lilypond_version.clone()))
        }
        other => (other.component().to_owned(), None),
    };

    Some(StoredDiagnostic {
        severity: diagnostic.severity.to_lsp(),
        code: diagnostic.code.to_string(),
        message: diagnostic.message.clone(),
        primary: StoredSpan {
            file: primary_path.as_str().to_owned(),
            start: diagnostic.primary.range.start().to_u32(),
            end: diagnostic.primary.range.end().to_u32(),
        },
        related,
        source_component,
        lilypond_version,
        tags: diagnostic.tags.iter().map(|tag| tag.to_lsp()).collect(),
    })
}

fn tag_from_lsp(value: u8) -> Option<DiagnosticTag> {
    match value {
        1 => Some(DiagnosticTag::Unnecessary),
        2 => Some(DiagnosticTag::Deprecated),
        _ => None,
    }
}

/// Reconstruct every part of a [`CachedOutcome`] from `stored`, minting fresh `FileId`s in `vfs`
/// for every path a stored span names.
fn rehydrate(entry_dir: &VfsPath, stored: StoredEntry, vfs: &mut Vfs) -> Result<CachedOutcome> {
    let mut files = BTreeMap::new();
    let diagnostics = rehydrate_diagnostics(stored.diagnostics, vfs, &mut files);
    let artifacts = rehydrate_artifacts(entry_dir, stored.artifacts)?;
    let source_entries = rehydrate_source_map(stored.source_map, vfs, &mut files);
    let invocation = rehydrate_invocation(stored.invocation)?;
    let lilypond_version = stored
        .lilypond_version
        .try_into()
        .unwrap_or_else(|_| lilytool::LilyPondVersion::new(0, 0, 0));

    let outcome = BuildOutcome {
        status: stored.status.into_status(),
        exit_code: stored.exit_code,
        diagnostics,
        files,
        artifacts,
        meta: BuildMeta {
            failed_files: stored.failed_files,
            locale_understood: stored.locale_understood,
            lilypond_version,
        },
        phases: Vec::new(),
        invocation,
        log: RawLog::default(),
    };

    Ok(CachedOutcome {
        outcome,
        source_map: SourceMap::from_entries(source_entries),
        cached_at: UNIX_EPOCH
            + Duration::from_millis(u64::try_from(stored.cached_at_unix_ms).unwrap_or(0)),
    })
}

/// Intern `path_str` into `vfs`, recording it in `files` — the shared step every part of
/// [`rehydrate`] needs to turn a stored path back into a real `FileId`.
fn intern_path(
    path_str: &str,
    vfs: &mut Vfs,
    files: &mut BTreeMap<FileId, VfsPath>,
) -> Option<FileId> {
    let path = VfsPath::new(path_str).ok()?;
    let id = vfs.file_id(&path);
    files.insert(id, path);
    Some(id)
}

fn rehydrate_diagnostics(
    stored: Vec<StoredDiagnostic>,
    vfs: &mut Vfs,
    files: &mut BTreeMap<FileId, VfsPath>,
) -> Vec<Diagnostic> {
    stored
        .into_iter()
        .filter_map(|diagnostic| rehydrate_one_diagnostic(diagnostic, vfs, files))
        .collect()
}

fn rehydrate_one_diagnostic(
    stored: StoredDiagnostic,
    vfs: &mut Vfs,
    files: &mut BTreeMap<FileId, VfsPath>,
) -> Option<Diagnostic> {
    let file = intern_path(&stored.primary.file, vfs, files)?;
    let range = TextRange::new(
        TextSize::new(stored.primary.start),
        TextSize::new(stored.primary.end),
    )
    .ok()?;
    let severity = Severity::from_lsp(stored.severity)?;
    let code = stored.code.parse::<DiagnosticCode>().ok()?;
    let related = stored
        .related
        .into_iter()
        .filter_map(|related| {
            let file = intern_path(&related.span.file, vfs, files)?;
            let range = TextRange::new(
                TextSize::new(related.span.start),
                TextSize::new(related.span.end),
            )
            .ok()?;
            Some(RelatedSpan::new(Span::new(file, range), related.message))
        })
        .collect();
    let source = match stored.source_component.as_str() {
        "lilybuild" => DiagnosticSource::LilyBuild {
            lilypond_version: stored.lilypond_version.unwrap_or_default(),
        },
        "lilyparse" => DiagnosticSource::LilyParse,
        "lilyls" => DiagnosticSource::LilyLs,
        "groblens" => DiagnosticSource::GrobLens,
        "grobtrace" => DiagnosticSource::GrobTrace,
        "lilyproject" => DiagnosticSource::LilyProject,
        _ => DiagnosticSource::LilyCore,
    };
    let tags = stored.tags.into_iter().filter_map(tag_from_lsp).collect();

    Some(Diagnostic {
        severity,
        code,
        message: stored.message,
        primary: Span::new(file, range),
        related,
        source,
        fixes: Vec::new(),
        tags,
    })
}

fn rehydrate_artifacts(entry_dir: &VfsPath, stored: Vec<StoredArtifact>) -> Result<Vec<Artifact>> {
    stored
        .into_iter()
        .map(|artifact| -> Result<Artifact> {
            Ok(Artifact {
                path: entry_dir
                    .join(&artifact.file_name)
                    .map_err(BuildError::Core)?,
                kind: artifact.kind.into_kind(),
                format: artifact.format,
                size: artifact.size,
                modified: None,
                toolchain_fingerprint: artifact.fingerprint,
            })
        })
        .collect()
}

fn rehydrate_source_map(
    stored: Vec<StoredSourceMapEntry>,
    vfs: &mut Vfs,
    files: &mut BTreeMap<FileId, VfsPath>,
) -> Vec<SourceMapEntry> {
    stored
        .into_iter()
        .filter_map(|entry| {
            let file = intern_path(&entry.span.file, vfs, files)?;
            let range = TextRange::new(
                TextSize::new(entry.span.start),
                TextSize::new(entry.span.end),
            )
            .ok()?;
            Some(SourceMapEntry {
                span: Span::new(file, range),
                region: SvgRegion {
                    artifact_index: entry.artifact_index,
                    element_index: entry.element_index,
                },
            })
        })
        .collect()
}

fn rehydrate_invocation(stored: StoredInvocation) -> Result<Invocation> {
    Ok(Invocation {
        binary: VfsPath::new(&stored.binary).map_err(BuildError::Core)?,
        binary_version: stored
            .binary_version
            .try_into()
            .unwrap_or_else(|_| lilytool::LilyPondVersion::new(0, 0, 0)),
        argv: stored.argv,
        cwd: VfsPath::new(&stored.cwd).map_err(BuildError::Core)?,
        env: stored.env,
        locale: stored.locale,
        locale_confirmed: stored.locale_confirmed,
    })
}

/// Test-only helpers for constructing a [`BuildCacheKey`] without a real [`BuildRequest`], used by
/// `crate::trust`'s doctests-adjacent unit tests.
#[cfg(test)]
pub(crate) mod tests_support {
    use super::BuildCacheKey;

    pub(crate) fn key(raw: &str) -> BuildCacheKey {
        BuildCacheKey(raw.to_owned())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap as StdBTreeMap;

    use lilycore::vfs::{CaseSensitivity, OsFileSystem};
    use lilyproject::include::CompilationUnit;
    use lilytool::{DiscoverySource, LilyPondVersion, Toolchain};

    use lilycore::diagnostic::CodeProducer;

    use super::*;
    use crate::request::BuildProfile;

    fn test_vfs() -> Vfs {
        Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        )
    }

    fn write_score(dir: &std::path::Path, content: &str) -> VfsPath {
        let path = dir.join("score.ly");
        std::fs::write(&path, content).unwrap();
        VfsPath::new(camino::Utf8Path::from_path(&path).unwrap()).unwrap()
    }

    fn toolchain() -> Toolchain {
        Toolchain::from_parts(
            VfsPath::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap(),
            LilyPondVersion::new(2, 26, 0),
            VfsPath::new("/opt/lily/share/lilypond").unwrap(),
            lilytool::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  crop (#f)  x\n  preview (#f)  x\n  print-pages (#t)  x\n  include-settings ('())  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
            )
            .unwrap(),
            DiscoverySource::Path,
        )
    }

    fn request(dir: &std::path::Path, score: &VfsPath) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let mut paths = StdBTreeMap::new();
        paths.insert(entry, score.clone());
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
            toolchain: toolchain(),
            working_dir: output_dir.clone(),
            output_dir,
            include_paths: Vec::new(),
            timeout: None,
            approval: crate::trust::Approval::for_level(crate::trust::TrustLevel::Trusted),
        }
    }

    #[test]
    fn the_same_inputs_always_produce_the_same_key() {
        let dir = tempfile::tempdir().unwrap();
        let score = write_score(dir.path(), "{ c4 }");
        let req = request(dir.path(), &score);
        let caps = req.toolchain.capabilities().clone();
        let cmdline = CommandLine::build(&req, &caps).unwrap();

        let first = BuildCacheKey::compute(&req, &cmdline).unwrap();
        let second = BuildCacheKey::compute(&req, &cmdline).unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn changing_an_included_file_s_content_changes_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let score = write_score(dir.path(), "{ c4 }");
        let req = request(dir.path(), &score);
        let caps = req.toolchain.capabilities().clone();
        let cmdline = CommandLine::build(&req, &caps).unwrap();
        let before = BuildCacheKey::compute(&req, &cmdline).unwrap();

        write_score(dir.path(), "{ d4 }");
        let after = BuildCacheKey::compute(&req, &cmdline).unwrap();
        assert_ne!(before, after);
    }

    /// The settings file a `-dinclude-settings` build loads, and the files it includes, are inputs:
    /// LilyForge rewriting its interpretation or performer at the same path must miss the cache,
    /// or the old copy's MIDI and trace keep being served until the score is edited.
    #[test]
    fn changing_a_settings_file_or_what_it_includes_changes_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let score = write_score(dir.path(), "{ c4 }");
        let performer = dir.path().join("performer.ly");
        std::fs::write(&performer, "% performer, first copy\n").unwrap();
        let settings = dir.path().join("settings.ly");
        std::fs::write(
            &settings,
            format!(
                "% LilyForge\n\\include \"{}\"\n",
                performer.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        let mut req = request(dir.path(), &score);
        req.profile = req.profile.with_option(
            "include-settings",
            DOptionValue::String(settings.to_string_lossy().into_owned()),
        );
        let key = || {
            let caps = req.toolchain.capabilities().clone();
            let cmdline = CommandLine::build(&req, &caps).unwrap();
            BuildCacheKey::compute(&req, &cmdline).unwrap()
        };
        let first = key();
        assert_eq!(first, key());

        std::fs::write(&performer, "% performer, second copy\n").unwrap();
        let second = key();
        assert_ne!(first, second, "an included settings file changed");

        std::fs::write(
            &settings,
            format!(
                "% LilyForge, again\n\\include \"{}\"\n",
                performer.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        assert_ne!(second, key(), "the settings file itself changed");
    }

    /// `with_global_settings` names a file on the command line alone, so its path is what tells a
    /// build that loads it from one that does not.
    #[test]
    fn a_global_settings_file_is_part_of_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let score = write_score(dir.path(), "{ c4 }");
        let base = request(dir.path(), &score);
        let key = |profile: BuildProfile| {
            let req = BuildRequest {
                profile,
                ..base.clone()
            };
            let caps = req.toolchain.capabilities().clone();
            let cmdline = CommandLine::build(&req, &caps).unwrap();
            BuildCacheKey::compute(&req, &cmdline).unwrap()
        };

        let without = key(base.profile.clone());
        let first = key(base.profile.clone().with_global_settings("/build/fonts.ly"));
        let renamed = key(base
            .profile
            .clone()
            .with_global_settings("/build/fonts-2.ly"));

        assert_ne!(without, first, "a settings file was added");
        assert_ne!(first, renamed, "the settings file was renamed");
    }

    #[test]
    fn an_include_line_is_unquoted_as_lilypond_unquotes_a_string() {
        assert_eq!(
            included_path(r#"\include "C:\\build\\a \"b\".ly""#).as_deref(),
            Some(r#"C:\build\a "b".ly"#)
        );
        assert_eq!(
            included_path("  \\include \"/b.ly\"").as_deref(),
            Some("/b.ly")
        );
        assert_eq!(included_path("% \\include \"/b.ly\""), None);
        assert_eq!(included_path("\\include \"/unterminated"), None);
    }

    #[test]
    fn touching_only_the_mtime_does_not_change_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let score = write_score(dir.path(), "{ c4 }");
        let req = request(dir.path(), &score);
        let caps = req.toolchain.capabilities().clone();
        let cmdline = CommandLine::build(&req, &caps).unwrap();
        let before = BuildCacheKey::compute(&req, &cmdline).unwrap();

        std::thread::sleep(Duration::from_millis(1100));
        // Windows requires write access (FILE_WRITE_ATTRIBUTES) to change the modified time; a
        // read-only handle from `File::open` is refused with `PermissionDenied`.
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(score.as_std_path())
            .unwrap();
        file.set_modified(SystemTime::now()).unwrap();

        let after = BuildCacheKey::compute(&req, &cmdline).unwrap();
        assert_eq!(before, after);
    }

    fn outcome_for(entry: FileId) -> BuildOutcome {
        let mut files = BTreeMap::new();
        files.insert(entry, VfsPath::new("/scores/score.ly").unwrap());
        BuildOutcome {
            status: BuildStatus::SucceededWithWarnings,
            exit_code: Some(0),
            diagnostics: vec![Diagnostic {
                severity: Severity::Warning,
                code: DiagnosticCode::new(CodeProducer::LilyBuild, 0),
                message: "a warning".to_owned(),
                primary: Span::empty(entry, TextSize::ZERO),
                related: Vec::new(),
                source: DiagnosticSource::LilyBuild {
                    lilypond_version: "2.26.0".to_owned(),
                },
                fixes: Vec::new(),
                tags: Vec::new(),
            }],
            files,
            artifacts: Vec::new(),
            meta: BuildMeta {
                failed_files: Vec::new(),
                locale_understood: true,
                lilypond_version: LilyPondVersion::new(2, 26, 0),
            },
            phases: Vec::new(),
            invocation: Invocation {
                binary: VfsPath::new("/opt/lily/bin/lilypond").unwrap(),
                binary_version: LilyPondVersion::new(2, 26, 0),
                argv: vec!["-dbackend=svg".to_owned()],
                cwd: VfsPath::new("/scores").unwrap(),
                env: Vec::new(),
                locale: "C.UTF-8".to_owned(),
                locale_confirmed: true,
            },
            log: RawLog::default(),
        }
    }

    #[test]
    fn a_put_entry_is_read_back_by_get() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let mut vfs = test_vfs();
        let entry = vfs.file_id(&VfsPath::new("/scores/score.ly").unwrap());
        let outcome = outcome_for(entry);
        let key = tests_support::key("deadbeef");

        store.put(&key, &outcome, &mut vfs).unwrap();
        let mut reader_vfs = test_vfs();
        let cached = store.get(&key, &mut reader_vfs).expect("a hit");
        assert_eq!(cached.outcome.status, BuildStatus::SucceededWithWarnings);
        assert_eq!(cached.outcome.diagnostics.len(), 1);
        assert_eq!(cached.outcome.diagnostics[0].message, "a warning");
    }

    #[test]
    fn a_failed_build_is_run_again_and_replaced() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let mut vfs = test_vfs();
        let entry = vfs.file_id(&VfsPath::new("/scores/score.ly").unwrap());
        let mut failed = outcome_for(entry);
        failed.status = BuildStatus::Failed;
        let key = tests_support::key("failed");

        let stored = store.put(&key, &failed, &mut vfs).unwrap();
        assert_eq!(stored.outcome.status, BuildStatus::Failed);
        assert!(store.get(&key, &mut vfs).is_none());

        store.put(&key, &outcome_for(entry), &mut vfs).unwrap();
        let cached = store.get(&key, &mut vfs).expect("a hit");
        assert_eq!(cached.outcome.status, BuildStatus::SucceededWithWarnings);
    }

    #[test]
    fn a_missing_entry_is_a_miss_not_a_failure() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let mut vfs = test_vfs();
        assert!(store.get(&tests_support::key("absent"), &mut vfs).is_none());
    }

    #[test]
    fn a_corrupt_entry_is_discarded_and_re_probed() {
        let store_dir = tempfile::tempdir().unwrap();
        let store_path =
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap();
        let store = ArtifactStore::new(store_path.clone());
        let key = tests_support::key("corrupt");
        let entry_dir = store_path.join(key.as_str()).unwrap();
        std::fs::create_dir_all(entry_dir.as_std_path()).unwrap();
        std::fs::write(
            entry_dir.join("meta.json").unwrap().as_std_path(),
            "not json",
        )
        .unwrap();

        let mut vfs = test_vfs();
        assert!(store.get(&key, &mut vfs).is_none());
        assert!(!entry_dir.as_std_path().exists());
    }

    #[test]
    fn gc_evicts_least_recently_used_entries_under_a_byte_quota() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let mut vfs = test_vfs();
        let entry = vfs.file_id(&VfsPath::new("/scores/score.ly").unwrap());

        for name in ["a", "b", "c"] {
            let outcome = outcome_for(entry);
            store
                .put(&tests_support::key(name), &outcome, &mut vfs)
                .unwrap();
        }

        // Stamp the LRU markers rather than sleeping between the writes and trusting wall-clock
        // time to have moved forward by the time the next one lands. This test is about the
        // *ordering* `gc` derives from those markers, not about the clock — and
        // under some virtual machines the clock is not reliably monotone. A
        // backwards step between two `put`s makes the newest entry look like the oldest, which
        // evicts precisely the one this test says must survive. Stamping is exact, needs no
        // sleeps, and states the intended order in the test rather than hoping for it.
        let now = SystemTime::now();
        for (name, seconds_ago) in [("a", 300), ("b", 200), ("c", 100)] {
            let marker = store
                .entry_dir(&tests_support::key(name))
                .join(".last-access")
                .unwrap();
            let when = now - Duration::from_secs(seconds_ago);
            let file = std::fs::File::create(marker.as_std_path()).unwrap();
            file.set_times(
                std::fs::FileTimes::new()
                    .set_accessed(when)
                    .set_modified(when),
            )
            .unwrap();
        }

        // Each of the three entries is roughly the same size; a quota just over one entry's worth
        // keeps the most recently used — `c`, per the stamps above — and evicts the other two.
        let one_entry = store.stats().total_bytes / 3;
        let report = store
            .gc(&CacheQuota {
                max_bytes: Some(one_entry + one_entry / 2),
                max_age: None,
            })
            .unwrap();
        assert_eq!(
            report.evicted, 2,
            "expected the two oldest entries evicted: {report:?}"
        );
        assert!(store.get(&tests_support::key("c"), &mut vfs).is_some());
    }

    #[test]
    fn clear_removes_every_entry() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let mut vfs = test_vfs();
        let entry = vfs.file_id(&VfsPath::new("/scores/score.ly").unwrap());
        store
            .put(&tests_support::key("x"), &outcome_for(entry), &mut vfs)
            .unwrap();

        let removed = store.clear().unwrap();
        assert_eq!(removed, 1);
        assert_eq!(store.stats().entries, 0);
    }

    #[test]
    fn concurrent_put_and_get_from_two_threads_does_not_corrupt_an_entry() {
        let store_dir = tempfile::tempdir().unwrap();
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(store_dir.path()).unwrap()).unwrap(),
        );
        let key = tests_support::key("shared");

        let handles: Vec<_> = (0..4)
            .map(|_| {
                let store = store.clone();
                let key = key.clone();
                std::thread::spawn(move || {
                    let mut vfs = test_vfs();
                    let entry = vfs.file_id(&VfsPath::new("/scores/score.ly").unwrap());
                    let outcome = outcome_for(entry);
                    store.put(&key, &outcome, &mut vfs).unwrap();
                    assert!(store.get(&key, &mut vfs).is_some());
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }

        let mut vfs = test_vfs();
        assert!(store.get(&key, &mut vfs).is_some());
    }
}
