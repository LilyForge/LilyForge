// SPDX-License-Identifier: MIT OR Apache-2.0

//! Durable, versioned recovery of unsaved editor buffers.
//!
//! The journal lives in the platform application-data directory, never in a project. Each buffer
//! is one independently replaceable JSON file, so malformed state for one score cannot prevent
//! the remaining entries from loading. Full snapshots are intentionally used: reconstruction has
//! no delta chain that can be broken by a missing checkpoint.
//!
//! An entry of a newer [`RECOVERY_JOURNAL_VERSION`] belongs to a newer LilyForge that was replaced by
//! this one. It is not shown, because it cannot be read for certain, and it is neither moved nor
//! deleted, so the newer version finds it again. A field added to [`RecoveredBuffer`] raises the
//! version: this is what tells an older build to leave the entry alone.

use std::collections::HashMap;
use std::io::ErrorKind;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lilycore::config::{write_atomic, write_atomic_bytes};
use lilycore::vfs::VfsPath;
use serde::{Deserialize, Serialize};

/// Current on-disk journal schema.
pub const RECOVERY_JOURNAL_VERSION: u32 = 1;
/// Maximum UTF-8 bytes protected by one entry.
pub const MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;
/// Maximum aggregate bytes retained by the journal.
pub const MAX_TOTAL_BYTES: u64 = 128 * 1024 * 1024;
/// Maximum number of independently recoverable buffers.
pub const MAX_ENTRIES: usize = 200;
/// Deferred entries older than this are eligible for bounded retention cleanup.
pub const RETENTION: Duration = Duration::from_secs(30 * 24 * 60 * 60);

const JOURNAL_DIR: &str = "recovery";
const ENTRIES_DIR: &str = "entries";
const SESSION_FILE: &str = "session.json";
const MAX_BROKEN_SIBLINGS: usize = 5;

/// Stable, opaque identity for one project/file pair.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RecoveryEntryId(String);

impl RecoveryEntryId {
    /// Parse a wire id produced by this service. Only 32 hexadecimal characters are accepted, so
    /// request parameters can never become arbitrary journal paths.
    #[must_use]
    pub fn from_opaque(value: &str) -> Option<Self> {
        (value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| Self(value.to_ascii_lowercase()))
    }

    /// The opaque identifier as wire-safe text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Collision-resistant fingerprint of the base bytes read from disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BufferBaseFingerprint(String);

impl BufferBaseFingerprint {
    /// Fingerprint `bytes` with BLAKE3.
    #[must_use]
    pub fn of(bytes: &[u8]) -> Self {
        Self(blake3::hash(bytes).to_hex().to_string())
    }
}

/// Whether a readable file existed when the first dirty snapshot established its base.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BaseDiskState {
    /// Base bytes were read and fingerprinted.
    #[default]
    Present,
    /// The path did not exist when editing began.
    Missing,
    /// The path existed or failed for another reason but its bytes could not be read.
    Inaccessible,
}

/// The lifecycle state of a recovery entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryDisposition {
    /// Awaiting a user decision.
    Pending,
    /// Restored into an editor buffer but deliberately still protected.
    Restored,
    /// Exported as an explicit copy but deliberately still protected.
    Exported,
    /// Kept for a later session.
    Deferred,
}

/// Relationship between the saved base and the file currently on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DiskRelationship {
    /// Disk still contains the bytes from which the editor buffer started.
    Unchanged,
    /// Disk changed independently; recovery must never choose a winner.
    Changed,
    /// The file no longer exists.
    Missing,
    /// The file exists but could not be read.
    Inaccessible,
}

/// Text encoding retained by a recovery snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryEncoding {
    /// UTF-8, the only encoding the current editor model accepts.
    Utf8,
}

/// Line-ending convention retained by a recovery snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RecoveryLineEnding {
    /// Line feed.
    Lf,
    /// Carriage return plus line feed.
    CrLf,
    /// Legacy carriage-return terminators.
    Cr,
}

/// A complete recoverable dirty buffer.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecoveredBuffer {
    /// On-disk schema version.
    pub schema_version: u32,
    /// Stable project/file identity.
    pub id: RecoveryEntryId,
    /// Project root, retained for explicit restoration and never written to logs.
    pub project_root: String,
    /// File path relative to the project root.
    pub relative_path: String,
    /// Best-effort canonical path used for identity diagnostics.
    pub canonical_path: String,
    /// Human-facing path; currently the project-relative path.
    pub display_path: String,
    /// Fingerprint of the exact base bytes read from disk.
    pub base_fingerprint: BufferBaseFingerprint,
    /// Whether those base bytes came from a readable file rather than an absent/inaccessible path.
    #[serde(default)]
    pub base_disk_state: BaseDiskState,
    /// Monotonic Monaco model generation.
    pub generation: u64,
    /// Source encoding.
    pub encoding: RecoveryEncoding,
    /// Whether the source carried a UTF-8 BOM.
    pub has_bom: bool,
    /// Source line-ending convention.
    pub line_ending: RecoveryLineEnding,
    /// Capture time as Unix milliseconds.
    pub captured_unix_ms: u64,
    /// LilyForge build version that captured the buffer.
    pub application_version: String,
    /// Complete current editor text.
    pub text: String,
    /// Current recovery lifecycle state.
    pub disposition: RecoveryDisposition,
}

/// Hand-written, not derived: `text` is real editor source and must never appear in a log line or
/// diagnostic export that formats this type with `{:?}` (NFR: "recovery source is never written
/// into ordinary logs or diagnostic exports by default"). Every other field is already exactly
/// the metadata `docs/PRIVACY.md`'s recovery section says logs may carry.
impl std::fmt::Debug for RecoveredBuffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RecoveredBuffer")
            .field("schema_version", &self.schema_version)
            .field("id", &self.id)
            .field("relative_path", &self.relative_path)
            .field("base_fingerprint", &self.base_fingerprint)
            .field("base_disk_state", &self.base_disk_state)
            .field("generation", &self.generation)
            .field("encoding", &self.encoding)
            .field("has_bom", &self.has_bom)
            .field("line_ending", &self.line_ending)
            .field("captured_unix_ms", &self.captured_unix_ms)
            .field("application_version", &self.application_version)
            .field("text_len", &self.text.len())
            .field("disposition", &self.disposition)
            .finish_non_exhaustive()
    }
}

/// Input for recording one dirty model generation.
#[derive(Debug, Clone)]
pub struct RecoveryRecord {
    /// Project root owning the buffer.
    pub project_root: VfsPath,
    /// Project-relative source path.
    pub relative_path: String,
    /// Monotonic editor generation.
    pub generation: u64,
    /// Source encoding.
    pub encoding: RecoveryEncoding,
    /// Whether the original source carried a UTF-8 BOM.
    pub has_bom: bool,
    /// Source line ending.
    pub line_ending: RecoveryLineEnding,
    /// Complete current text.
    pub text: String,
}

/// One entry plus its current disk relationship.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCandidate {
    /// Recoverable metadata and text.
    pub buffer: RecoveredBuffer,
    /// Relationship to current disk content.
    pub disk_relationship: DiskRelationship,
}

/// State left by the previous application process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SessionExitState {
    /// The previous process completed its required persistence flush.
    Clean,
    /// The previous process left a running marker.
    Unclean,
    /// No trustworthy previous marker was available.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum MarkerState {
    Running,
    Clean,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionMarker {
    schema_version: u32,
    session_id: String,
    state: MarkerState,
    started_unix_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    finished_unix_ms: Option<u64>,
    application_version: String,
    /// How many times in a row a process has started with the previous marker still `Running`.
    /// Reset to zero by [`RecoveryService::mark_clean`]; carried forward and incremented by
    /// [`RecoveryService::start`] whenever the marker it just read was still `Running`.
    /// `#[serde(default)]` reads a marker written before this field existed as `0`, the correct
    /// "nothing counted yet" value, rather than failing to parse: corrupt or older local state must
    /// never prevent startup.
    #[serde(default)]
    consecutive_unclean_starts: u32,
}

/// How many consecutive unclean starts — repeated startup failure — before the shell offers a
/// visible **Start in Safe Mode** route, rather than only the documented `--safe-mode` flag. Three:
/// enough that one ordinary crash never triggers it, low enough that a genuine crash loop is caught
/// quickly. A graceful shutdown (clean or otherwise, including a user-chosen safe-mode relaunch)
/// resets the count.
pub const SAFE_MODE_SUGGESTION_THRESHOLD: u32 = 3;

/// Startup facts exposed to the shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecoveryStartup {
    /// What the previous lifecycle marker proves.
    pub previous_exit: SessionExitState,
    /// Whether this process suppresses automatic restoration and nonessential caches.
    pub safe_mode: bool,
    /// How many times in a row a process has started right after an unclean exit.
    pub consecutive_unclean_starts: u32,
}

impl RecoveryStartup {
    /// Whether the shell should offer a visible **Start in Safe Mode** route, rather than only the
    /// `--safe-mode` flag: enough consecutive unclean starts to look like a crash loop, and not
    /// already running in safe mode (which would make the suggestion meaningless).
    #[must_use]
    pub const fn should_suggest_safe_mode(&self) -> bool {
        !self.safe_mode && self.consecutive_unclean_starts >= SAFE_MODE_SUGGESTION_THRESHOLD
    }
}

/// Failures that prevent a requested recovery mutation.
#[derive(Debug, thiserror::Error)]
pub enum RecoveryError {
    /// A path could not be represented or joined.
    #[error(transparent)]
    Core(#[from] lilycore::error::CoreError),
    /// A journal file could not be read or changed.
    #[error("cannot {operation} recovery state at {path}: {source}")]
    Io {
        /// Operation being attempted.
        operation: &'static str,
        /// Affected path.
        path: VfsPath,
        /// Underlying I/O failure.
        #[source]
        source: std::io::Error,
    },
    /// An entry exceeded the documented per-buffer limit.
    #[error("recovery entry is {actual} bytes; the limit is {limit} bytes")]
    EntryTooLarge {
        /// Actual snapshot size.
        actual: usize,
        /// Configured limit.
        limit: usize,
    },
    /// Retaining another entry would exceed a global bound.
    #[error("recovery journal limit exceeded: {entries} entries and {bytes} bytes")]
    JournalLimit {
        /// Retained entry count.
        entries: usize,
        /// Retained byte count.
        bytes: u64,
    },
    /// The requested recovery id does not exist.
    #[error("no recovery entry named {id}")]
    NotFound {
        /// Requested id.
        id: String,
    },
    /// A serialisable in-memory entry could not be encoded.
    #[error("cannot serialise recovery entry {id}: {source}")]
    Serialise {
        /// Entry id.
        id: String,
        /// JSON failure.
        #[source]
        source: serde_json::Error,
    },
}

/// Rust-owned coordinator for journal entries and the clean/unclean marker.
#[derive(Debug)]
pub struct RecoveryService {
    entries: VfsPath,
    marker: VfsPath,
    application_version: String,
    startup: RecoveryStartup,
    tombstones: Mutex<HashMap<RecoveryEntryId, u64>>,
    entry_locks: Mutex<HashMap<RecoveryEntryId, Arc<Mutex<()>>>>,
    capacity_lock: Mutex<()>,
}

impl RecoveryService {
    /// Inspect the previous marker, quarantine it if malformed, then durably mark this process as
    /// running before ordinary work begins.
    ///
    /// # Errors
    ///
    /// If the journal directory or running marker cannot be created.
    pub fn start(
        data_dir: &VfsPath,
        application_version: impl Into<String>,
        safe_mode: bool,
    ) -> Result<Self, RecoveryError> {
        let root = data_dir.join(JOURNAL_DIR)?;
        let entries = root.join(ENTRIES_DIR)?;
        let marker = root.join(SESSION_FILE)?;
        std::fs::create_dir_all(entries.as_std_path()).map_err(|source| RecoveryError::Io {
            operation: "create",
            path: entries.clone(),
            source,
        })?;

        let (previous_exit, previous_consecutive_unclean) = previous_exit_state(&marker);
        let consecutive_unclean_starts = match previous_exit {
            SessionExitState::Unclean => previous_consecutive_unclean.saturating_add(1),
            SessionExitState::Clean | SessionExitState::Unknown => 0,
        };
        let application_version = application_version.into();
        let started = now_ms();
        let running = SessionMarker {
            schema_version: RECOVERY_JOURNAL_VERSION,
            session_id: format!("{}-{started}", std::process::id()),
            state: MarkerState::Running,
            started_unix_ms: started,
            finished_unix_ms: None,
            application_version: application_version.clone(),
            consecutive_unclean_starts,
        };
        write_marker(&marker, &running)?;

        Ok(Self {
            entries,
            marker,
            application_version,
            startup: RecoveryStartup {
                previous_exit,
                safe_mode,
                consecutive_unclean_starts,
            },
            tombstones: Mutex::new(HashMap::new()),
            entry_locks: Mutex::new(HashMap::new()),
            capacity_lock: Mutex::new(()),
        })
    }

    /// Facts established before project/session restoration begins.
    #[must_use]
    pub const fn startup(&self) -> RecoveryStartup {
        self.startup
    }

    /// Record a complete dirty-buffer snapshot unless a newer generation or durable-save
    /// tombstone already exists.
    ///
    /// # Errors
    ///
    /// If limits are exceeded or the snapshot cannot be read/written atomically.
    pub fn record(&self, input: RecoveryRecord) -> Result<RecoveryEntryId, RecoveryError> {
        let size = input.text.len();
        if size > MAX_ENTRY_BYTES {
            return Err(RecoveryError::EntryTooLarge {
                actual: size,
                limit: MAX_ENTRY_BYTES,
            });
        }
        let id = recovery_id(&input.project_root, &input.relative_path);
        let entry_lock = self.entry_lock(&id);
        let _entry_guard = entry_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self
            .tombstones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&id)
            .is_some_and(|generation| *generation >= input.generation)
        {
            return Ok(id);
        }

        let entry_path = self.entry_path(&id)?;
        // The buffer being typed into now needs the place. The other text is kept beside it.
        if is_newer_entry(&entry_path) {
            quarantine(&entry_path);
        }
        let existing = read_entry(&entry_path).ok();
        if existing
            .as_ref()
            .is_some_and(|entry| entry.generation >= input.generation)
        {
            return Ok(id);
        }

        let disk_path = input.project_root.join(&input.relative_path)?;
        let (base_fingerprint, base_disk_state) = existing.as_ref().map_or_else(
            || match std::fs::read(disk_path.as_std_path()) {
                Ok(bytes) => (BufferBaseFingerprint::of(&bytes), BaseDiskState::Present),
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    (BufferBaseFingerprint::of(&[]), BaseDiskState::Missing)
                }
                Err(_) => (BufferBaseFingerprint::of(&[]), BaseDiskState::Inaccessible),
            },
            |entry| (entry.base_fingerprint.clone(), entry.base_disk_state),
        );
        let canonical_path = std::fs::canonicalize(disk_path.as_std_path())
            .ok()
            .and_then(|path| path.to_str().map(str::to_owned))
            .unwrap_or_else(|| disk_path.as_str().to_owned());
        let buffer = RecoveredBuffer {
            schema_version: RECOVERY_JOURNAL_VERSION,
            id: id.clone(),
            project_root: input.project_root.as_str().to_owned(),
            relative_path: input.relative_path.clone(),
            canonical_path,
            display_path: input.relative_path,
            base_fingerprint,
            base_disk_state,
            generation: input.generation,
            encoding: input.encoding,
            has_bom: input.has_bom,
            line_ending: input.line_ending,
            captured_unix_ms: now_ms(),
            application_version: self.application_version.clone(),
            text: input.text,
            disposition: RecoveryDisposition::Pending,
        };
        let json = serialise_entry(&buffer)?;
        let _capacity_guard = self
            .capacity_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.ensure_capacity(&entry_path, existing.is_none(), json.len() as u64)?;
        write_atomic(&entry_path, &json)?;
        Ok(id)
    }

    /// Load every valid entry independently, quarantining malformed files and reporting their
    /// relationship with disk at call time. An entry of a newer version is left where it is.
    ///
    /// # Errors
    ///
    /// If the entries directory itself cannot be enumerated.
    pub fn list(&self) -> Result<Vec<RecoveryCandidate>, RecoveryError> {
        let mut candidates = Vec::new();
        let directory =
            std::fs::read_dir(self.entries.as_std_path()).map_err(|source| RecoveryError::Io {
                operation: "scan",
                path: self.entries.clone(),
                source,
            })?;
        for item in directory {
            let Ok(item) = item else { continue };
            let Ok(path) = VfsPath::new(item.path().to_string_lossy().as_ref()) else {
                continue;
            };
            if path.as_utf8_path().extension() != Some("json") {
                continue;
            }
            match read_entry(&path) {
                Ok(buffer) if buffer.schema_version == RECOVERY_JOURNAL_VERSION => {
                    if is_expired(&buffer) {
                        let _ = std::fs::remove_file(path.as_std_path());
                        continue;
                    }
                    let disk_relationship = disk_relationship(&buffer);
                    candidates.push(RecoveryCandidate {
                        buffer,
                        disk_relationship,
                    });
                }
                Ok(_) | Err(_) if is_newer_entry(&path) => {
                    tracing::warn!(
                        "a recovery entry was written by a newer LilyForge; it is kept for it"
                    );
                }
                Ok(_) | Err(_) => quarantine(&path),
            }
        }
        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.buffer.captured_unix_ms));
        Ok(candidates)
    }

    /// Read one valid recovery entry.
    ///
    /// # Errors
    ///
    /// If it is missing or unreadable.
    pub fn read(&self, id: &RecoveryEntryId) -> Result<RecoveredBuffer, RecoveryError> {
        let path = self.entry_path(id)?;
        read_entry(&path)
    }

    /// Read one entry together with its current disk relationship.
    ///
    /// # Errors
    ///
    /// If the entry is missing or unreadable.
    pub fn candidate(&self, id: &RecoveryEntryId) -> Result<RecoveryCandidate, RecoveryError> {
        let buffer = self.read(id)?;
        let disk_relationship = disk_relationship(&buffer);
        Ok(RecoveryCandidate {
            buffer,
            disk_relationship,
        })
    }

    /// Mark an entry deferred without deleting its protected text.
    ///
    /// # Errors
    ///
    /// If it cannot be read or replaced atomically.
    pub fn defer(&self, id: &RecoveryEntryId) -> Result<(), RecoveryError> {
        self.set_disposition(id, RecoveryDisposition::Deferred)
    }

    /// Mark an entry restored without deleting its protected text.
    ///
    /// # Errors
    ///
    /// If it cannot be read or replaced atomically.
    pub fn mark_restored(&self, id: &RecoveryEntryId) -> Result<(), RecoveryError> {
        self.set_disposition(id, RecoveryDisposition::Restored)
    }

    /// Export an entry to an explicit user-selected path, never its original project file
    /// implicitly.
    ///
    /// # Errors
    ///
    /// If the entry cannot be read or the target cannot be written durably.
    pub fn export(&self, id: &RecoveryEntryId, target: &VfsPath) -> Result<(), RecoveryError> {
        let entry_lock = self.entry_lock(id);
        let _entry_guard = entry_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut buffer = self.read(id)?;
        let mut bytes = Vec::with_capacity(buffer.text.len() + 3);
        if buffer.has_bom {
            bytes.extend_from_slice("\u{feff}".as_bytes());
        }
        let text = match buffer.line_ending {
            RecoveryLineEnding::Lf => buffer.text.replace("\r\n", "\n"),
            RecoveryLineEnding::CrLf => buffer.text.replace("\r\n", "\n").replace('\n', "\r\n"),
            RecoveryLineEnding::Cr => buffer
                .text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', "\r"),
        };
        bytes.extend_from_slice(text.as_bytes());
        write_atomic_bytes(target, &bytes)?;
        buffer.disposition = RecoveryDisposition::Exported;
        write_entry(&self.entry_path(id)?, &buffer)
    }

    /// Explicitly discard one entry.
    ///
    /// # Errors
    ///
    /// If deletion fails for a reason other than the entry already being absent.
    pub fn discard(&self, id: &RecoveryEntryId) -> Result<(), RecoveryError> {
        let entry_lock = self.entry_lock(id);
        let _entry_guard = entry_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Ok(buffer) = self.read(id) {
            self.advance_tombstone(id, buffer.generation);
        }
        self.discard_unlocked(id)
    }

    fn discard_unlocked(&self, id: &RecoveryEntryId) -> Result<(), RecoveryError> {
        let path = self.entry_path(id)?;
        match std::fs::remove_file(path.as_std_path()) {
            Ok(()) => Ok(()),
            Err(source) if source.kind() == ErrorKind::NotFound => Ok(()),
            Err(source) => Err(RecoveryError::Io {
                operation: "discard",
                path,
                source,
            }),
        }
    }

    /// Remove protection only after a source save is durably confirmed and remember its
    /// generation so a late debounced write cannot resurrect it.
    ///
    /// # Errors
    ///
    /// If journal cleanup fails.
    pub fn mark_saved(
        &self,
        project_root: &VfsPath,
        relative_path: &str,
        generation: u64,
    ) -> Result<(), RecoveryError> {
        let id = recovery_id(project_root, relative_path);
        let entry_lock = self.entry_lock(&id);
        let _entry_guard = entry_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.advance_tombstone(&id, generation);
        let path = self.entry_path(&id)?;
        if is_newer_entry(&path)
            || read_entry(&path)
                .ok()
                .is_some_and(|buffer| buffer.generation > generation)
        {
            return Ok(());
        }
        self.discard_unlocked(&id)
    }

    /// Mark this process clean only after callers have flushed every required state resource.
    ///
    /// # Errors
    ///
    /// If the clean marker cannot be replaced durably.
    pub fn mark_clean(&self) -> Result<(), RecoveryError> {
        let previous = std::fs::read_to_string(self.marker.as_std_path())
            .ok()
            .and_then(|text| serde_json::from_str::<SessionMarker>(&text).ok());
        let marker = SessionMarker {
            schema_version: RECOVERY_JOURNAL_VERSION,
            session_id: previous.as_ref().map_or_else(
                || format!("{}-{}", std::process::id(), now_ms()),
                |value| value.session_id.clone(),
            ),
            state: MarkerState::Clean,
            started_unix_ms: previous
                .as_ref()
                .map_or_else(now_ms, |value| value.started_unix_ms),
            finished_unix_ms: Some(now_ms()),
            application_version: self.application_version.clone(),
            // A completed clean shutdown breaks a crash-loop streak, whether it was ordinary or a
            // user-chosen safe-mode relaunch.
            consecutive_unclean_starts: 0,
        };
        write_marker(&self.marker, &marker)
    }

    fn set_disposition(
        &self,
        id: &RecoveryEntryId,
        disposition: RecoveryDisposition,
    ) -> Result<(), RecoveryError> {
        let entry_lock = self.entry_lock(id);
        let _entry_guard = entry_lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let path = self.entry_path(id)?;
        let mut buffer = read_entry(&path)?;
        buffer.disposition = disposition;
        write_entry(&path, &buffer)
    }

    fn entry_path(&self, id: &RecoveryEntryId) -> Result<VfsPath, RecoveryError> {
        Ok(self.entries.join(format!("{}.json", id.as_str()))?)
    }

    fn entry_lock(&self, id: &RecoveryEntryId) -> Arc<Mutex<()>> {
        self.entry_locks
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(id.clone())
            .or_insert_with(|| Arc::new(Mutex::new(())))
            .clone()
    }

    fn advance_tombstone(&self, id: &RecoveryEntryId, generation: u64) {
        self.tombstones
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(id.clone())
            .and_modify(|current| *current = (*current).max(generation))
            .or_insert(generation);
    }

    fn ensure_capacity(
        &self,
        target: &VfsPath,
        is_new: bool,
        incoming: u64,
    ) -> Result<(), RecoveryError> {
        let mut entries = 0_usize;
        let mut bytes = 0_u64;
        let directory =
            std::fs::read_dir(self.entries.as_std_path()).map_err(|source| RecoveryError::Io {
                operation: "measure",
                path: self.entries.clone(),
                source,
            })?;
        for item in directory.flatten() {
            if item
                .path()
                .extension()
                .and_then(|extension| extension.to_str())
                != Some("json")
            {
                continue;
            }
            if let Ok(metadata) = item.metadata() {
                entries += 1;
                bytes = bytes.saturating_add(metadata.len());
            }
        }
        let replaced = std::fs::metadata(target.as_std_path()).map_or(0, |metadata| metadata.len());
        let retained_bytes = bytes.saturating_sub(replaced).saturating_add(incoming);
        if entries + usize::from(is_new) > MAX_ENTRIES || retained_bytes > MAX_TOTAL_BYTES {
            return Err(RecoveryError::JournalLimit {
                entries: entries + usize::from(is_new),
                bytes: retained_bytes,
            });
        }
        Ok(())
    }
}

fn recovery_id(root: &VfsPath, relative_path: &str) -> RecoveryEntryId {
    let mut hasher = blake3::Hasher::new();
    hasher.update(root.as_str().as_bytes());
    hasher.update(&[0]);
    hasher.update(relative_path.as_bytes());
    let hex = hasher.finalize().to_hex().to_string();
    RecoveryEntryId(hex[..32].to_owned())
}

/// The previous marker's exit state, plus how many consecutive unclean starts it had already
/// accumulated (`0` for a clean, missing or quarantined marker — see [`SessionMarker::
/// consecutive_unclean_starts`]'s own doc for why an absent/corrupt marker starts the count over
/// rather than propagating an unknowable value).
fn previous_exit_state(marker: &VfsPath) -> (SessionExitState, u32) {
    let Ok(text) = std::fs::read_to_string(marker.as_std_path()) else {
        return (SessionExitState::Unknown, 0);
    };
    match serde_json::from_str::<SessionMarker>(&text) {
        Ok(value) if value.schema_version == RECOVERY_JOURNAL_VERSION => match value.state {
            MarkerState::Running => (SessionExitState::Unclean, value.consecutive_unclean_starts),
            MarkerState::Clean => (SessionExitState::Clean, 0),
        },
        Ok(_) | Err(_) => {
            quarantine(marker);
            (SessionExitState::Unknown, 0)
        }
    }
}

fn write_marker(path: &VfsPath, marker: &SessionMarker) -> Result<(), RecoveryError> {
    let json = serde_json::to_string_pretty(marker).map_err(|source| RecoveryError::Serialise {
        id: "session-marker".to_owned(),
        source,
    })?;
    write_atomic(path, &json)?;
    Ok(())
}

fn write_entry(path: &VfsPath, entry: &RecoveredBuffer) -> Result<(), RecoveryError> {
    let json = serialise_entry(entry)?;
    write_atomic(path, &json)?;
    Ok(())
}

fn serialise_entry(entry: &RecoveredBuffer) -> Result<String, RecoveryError> {
    serde_json::to_string(entry).map_err(|source| RecoveryError::Serialise {
        id: entry.id.as_str().to_owned(),
        source,
    })
}

fn read_entry(path: &VfsPath) -> Result<RecoveredBuffer, RecoveryError> {
    let text = std::fs::read_to_string(path.as_std_path()).map_err(|source| RecoveryError::Io {
        operation: "read",
        path: path.clone(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| RecoveryError::Serialise {
        id: path.file_name().unwrap_or("unknown").to_owned(),
        source,
    })
}

/// Whether the entry at `path` says it was written to a later version of the journal's format. Asked
/// of the bare JSON, since the entry's other fields may have changed in any way.
fn is_newer_entry(path: &VfsPath) -> bool {
    std::fs::read_to_string(path.as_std_path())
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|entry| entry.get("schema_version")?.as_u64())
        .is_some_and(|version| version > u64::from(RECOVERY_JOURNAL_VERSION))
}

fn disk_relationship(buffer: &RecoveredBuffer) -> DiskRelationship {
    let Ok(path) = VfsPath::new(&buffer.canonical_path) else {
        return DiskRelationship::Inaccessible;
    };
    match (buffer.base_disk_state, std::fs::read(path.as_std_path())) {
        (BaseDiskState::Present, Ok(bytes))
            if BufferBaseFingerprint::of(&bytes) == buffer.base_fingerprint =>
        {
            DiskRelationship::Unchanged
        }
        (BaseDiskState::Present | BaseDiskState::Missing, Ok(_)) => DiskRelationship::Changed,
        (_, Err(error)) if error.kind() == ErrorKind::NotFound => DiskRelationship::Missing,
        (BaseDiskState::Inaccessible, _) | (_, Err(_)) => DiskRelationship::Inaccessible,
    }
}

fn is_expired(buffer: &RecoveredBuffer) -> bool {
    matches!(buffer.disposition, RecoveryDisposition::Deferred)
        && now_ms().saturating_sub(buffer.captured_unix_ms)
            > u64::try_from(RETENTION.as_millis()).unwrap_or(u64::MAX)
}

fn quarantine(path: &VfsPath) {
    let broken = format!(
        "{}.broken-{}",
        path.file_name().unwrap_or("recovery.json"),
        now_ms()
    );
    if let Some(parent) = path.parent().and_then(|parent| parent.join(broken).ok()) {
        if std::fs::rename(path.as_std_path(), parent.as_std_path()).is_ok() {
            prune_broken_siblings(path);
        }
    }
}

fn prune_broken_siblings(path: &VfsPath) {
    let Some(parent) = path.parent() else { return };
    let prefix = format!("{}.broken-", path.file_name().unwrap_or("recovery.json"));
    let Ok(directory) = std::fs::read_dir(parent.as_std_path()) else {
        return;
    };
    let mut broken: Vec<_> = directory
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
        .collect();
    broken.sort_by_key(std::fs::DirEntry::file_name);
    let excess = broken.len().saturating_sub(MAX_BROKEN_SIBLINGS);
    for entry in broken.into_iter().take(excess) {
        let _ = std::fs::remove_file(entry.path());
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use proptest::prop_assert_eq;

    fn service() -> (tempfile::TempDir, VfsPath, RecoveryService) {
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(temp.path().to_string_lossy().as_ref()).unwrap();
        let data = root.join("data").unwrap();
        let service = RecoveryService::start(&data, "test", false).unwrap();
        (temp, root, service)
    }

    fn record(root: &VfsPath, generation: u64, text: &str) -> RecoveryRecord {
        RecoveryRecord {
            project_root: root.clone(),
            relative_path: "score.ly".to_owned(),
            generation,
            encoding: RecoveryEncoding::Utf8,
            has_bom: false,
            line_ending: RecoveryLineEnding::Lf,
            text: text.to_owned(),
        }
    }

    #[test]
    fn round_trip_preserves_exact_text_and_metadata() {
        let (_temp, root, service) = service();
        std::fs::write(root.join("score.ly").unwrap().as_std_path(), b"{ c4 }\n").unwrap();
        let id = service.record(record(&root, 7, "{ d4 }\n")).unwrap();
        let loaded = service.read(&id).unwrap();
        assert_eq!(loaded.text, "{ d4 }\n");
        assert_eq!(loaded.generation, 7);
        assert_eq!(loaded.schema_version, RECOVERY_JOURNAL_VERSION);
        assert_eq!(loaded.base_disk_state, BaseDiskState::Present);
        assert_eq!(
            service.list().unwrap()[0].disk_relationship,
            DiskRelationship::Unchanged
        );
    }

    #[test]
    fn debug_never_includes_source_text_or_paths() {
        let (_temp, root, service) = service();
        let id = service
            .record(record(&root, 1, "SECRET-MELODY-c4-d4-e4"))
            .unwrap();
        let buffer = service.read(&id).unwrap();
        let rendered = format!("{buffer:?}");
        assert!(
            !rendered.contains("SECRET-MELODY"),
            "Debug output must never include recovery source text: {rendered}"
        );
        assert!(
            !rendered.contains(root.as_str()),
            "Debug output must never include the project root path: {rendered}"
        );
        assert!(rendered.contains("text_len"), "{rendered}");
    }

    #[test]
    fn an_entry_over_the_per_buffer_limit_is_rejected() {
        let (_temp, root, service) = service();
        let oversized = "a".repeat(MAX_ENTRY_BYTES + 1);
        let error = service.record(record(&root, 1, &oversized)).unwrap_err();
        assert!(matches!(
            error,
            RecoveryError::EntryTooLarge { actual, limit }
                if actual == MAX_ENTRY_BYTES + 1 && limit == MAX_ENTRY_BYTES
        ));
        assert!(service.list().unwrap().is_empty());
    }

    #[test]
    fn the_total_retained_bytes_bound_is_enforced() {
        let (_temp, _root, service) = service();
        // Exercised directly against the real capacity check rather than by actually writing
        // `MAX_TOTAL_BYTES` (128 MiB) of fixture text to disk: the arithmetic under test —
        // `retained + incoming > MAX_TOTAL_BYTES` — does not depend on the bytes being real
        // recovery entries, only on what `ensure_capacity` measures on disk plus what is about to
        // be added, and an empty journal measures as zero either way.
        let target = service.entries.join("would-be-entry.json").unwrap();
        let error = service
            .ensure_capacity(&target, true, MAX_TOTAL_BYTES + 1)
            .unwrap_err();
        assert!(matches!(
            error,
            RecoveryError::JournalLimit { bytes, .. } if bytes == MAX_TOTAL_BYTES + 1
        ));
        service
            .ensure_capacity(&target, true, MAX_TOTAL_BYTES)
            .unwrap();
    }

    #[test]
    fn the_total_entry_count_bound_is_enforced() {
        let (_temp, root, service) = service();
        for index in 0..MAX_ENTRIES {
            let mut record = record(&root, 1, "x");
            record.relative_path = format!("score-{index}.ly");
            service.record(record).unwrap();
        }
        assert_eq!(service.list().unwrap().len(), MAX_ENTRIES);

        let mut one_too_many = record(&root, 1, "x");
        one_too_many.relative_path = format!("score-{MAX_ENTRIES}.ly");
        let error = service.record(one_too_many).unwrap_err();
        assert!(matches!(
            error,
            RecoveryError::JournalLimit { entries, .. } if entries == MAX_ENTRIES + 1
        ));
        assert_eq!(
            service.list().unwrap().len(),
            MAX_ENTRIES,
            "a rejected entry must not partially land in the journal"
        );
    }

    #[test]
    fn a_deferred_entry_past_the_retention_window_is_pruned_on_the_next_scan() {
        let (_temp, root, service) = service();
        let id = service
            .record(record(&root, 1, "old deferred text"))
            .unwrap();
        service.defer(&id).unwrap();

        // Back-date the entry past `RETENTION` directly on disk: `record()` always stamps the
        // current time, so an expired deferred entry can only be produced this way in a fast,
        // deterministic test rather than by actually waiting 30 days.
        let path = service.entry_path(&id).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path.as_std_path()).unwrap()).unwrap();
        let retention_ms = u64::try_from(RETENTION.as_millis()).unwrap_or(u64::MAX);
        let expired_capture = now_ms().saturating_sub(retention_ms + 1);
        json["captured_unix_ms"] = serde_json::json!(expired_capture);
        std::fs::write(path.as_std_path(), serde_json::to_vec(&json).unwrap()).unwrap();

        assert!(service.list().unwrap().is_empty());
        assert!(
            !path.as_std_path().exists(),
            "an expired deferred entry is removed, not merely hidden, on the next scan"
        );
    }

    #[test]
    fn a_deferred_entry_within_the_retention_window_survives_a_scan() {
        let (_temp, root, service) = service();
        let id = service
            .record(record(&root, 1, "recent deferred text"))
            .unwrap();
        service.defer(&id).unwrap();

        let listed = service.list().unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].buffer.id, id);
    }

    #[test]
    fn a_file_created_after_a_missing_base_is_changed_even_when_it_is_empty() {
        let (_temp, root, service) = service();
        service.record(record(&root, 1, "new buffer")).unwrap();
        assert_eq!(
            service.list().unwrap()[0].disk_relationship,
            DiskRelationship::Missing
        );
        std::fs::write(root.join("score.ly").unwrap().as_std_path(), b"").unwrap();
        assert_eq!(
            service.list().unwrap()[0].disk_relationship,
            DiskRelationship::Changed
        );
    }

    #[test]
    fn stale_save_never_removes_newer_recovery_and_tombstones_block_late_writes() {
        let (_temp, root, service) = service();
        let id = service.record(record(&root, 9, "latest")).unwrap();
        service.record(record(&root, 8, "stale")).unwrap();
        assert_eq!(service.read(&id).unwrap().text, "latest");
        service.mark_saved(&root, "score.ly", 8).unwrap();
        assert_eq!(
            service.read(&id).unwrap().text,
            "latest",
            "an older save completion cannot resolve newer dirty text"
        );
        service.mark_saved(&root, "score.ly", 9).unwrap();
        service.record(record(&root, 9, "late")).unwrap();
        assert!(service.list().unwrap().is_empty());
        service.record(record(&root, 10, "new edit")).unwrap();
        assert_eq!(service.list().unwrap()[0].buffer.text, "new edit");
        service.discard(&id).unwrap();
        service
            .record(record(&root, 10, "late after discard"))
            .unwrap();
        assert!(service.list().unwrap().is_empty());
        service
            .record(record(&root, 11, "edit after discard"))
            .unwrap();
        assert_eq!(service.list().unwrap()[0].buffer.text, "edit after discard");
    }

    #[test]
    fn concurrent_writes_keep_the_highest_generation() {
        let (_temp, root, service) = service();
        let service = Arc::new(service);
        let barrier = Arc::new(std::sync::Barrier::new(33));
        let mut threads = Vec::new();
        for generation in 0..32 {
            let service = Arc::clone(&service);
            let root = root.clone();
            let barrier = Arc::clone(&barrier);
            threads.push(std::thread::spawn(move || {
                barrier.wait();
                service
                    .record(record(&root, generation, &generation.to_string()))
                    .unwrap();
            }));
        }
        barrier.wait();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(service.list().unwrap()[0].buffer.generation, 31);
    }

    #[test]
    fn corrupt_entry_is_quarantined_without_hiding_valid_sibling() {
        let (_temp, root, service) = service();
        service.record(record(&root, 1, "safe")).unwrap();
        std::fs::write(
            service.entries.join("corrupt.json").unwrap().as_std_path(),
            b"{",
        )
        .unwrap();
        let listed = service.list().unwrap();
        assert_eq!(listed.len(), 1);
        let names: Vec<_> = std::fs::read_dir(service.entries.as_std_path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names
            .iter()
            .any(|name| name.starts_with("corrupt.json.broken-")));
    }

    /// Rewrite the entry as a later version would: another schema number and a field unknown here.
    fn make_newer(service: &RecoveryService, id: &RecoveryEntryId) -> (VfsPath, String) {
        let path = service.entry_path(id).unwrap();
        let mut json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(path.as_std_path()).unwrap()).unwrap();
        json["schema_version"] = serde_json::json!(RECOVERY_JOURNAL_VERSION + 1);
        json["a_later_field"] = serde_json::json!(true);
        let text = json.to_string();
        std::fs::write(path.as_std_path(), &text).unwrap();
        (path, text)
    }

    #[test]
    fn an_entry_of_a_newer_version_is_left_for_that_version() {
        let (_temp, root, service) = service();
        let id = service.record(record(&root, 1, "future")).unwrap();
        let (path, text) = make_newer(&service, &id);

        assert!(service.list().unwrap().is_empty());
        // Saving the file here says nothing about text this version never showed.
        service.mark_saved(&root, "score.ly", 9).unwrap();
        assert_eq!(std::fs::read_to_string(path.as_std_path()).unwrap(), text);
    }

    #[test]
    fn editing_the_same_file_sets_a_newer_versions_entry_aside_and_keeps_it() {
        let (_temp, root, service) = service();
        let id = service.record(record(&root, 1, "future")).unwrap();
        let (_, text) = make_newer(&service, &id);

        service.record(record(&root, 2, "now")).unwrap();
        assert_eq!(service.list().unwrap()[0].buffer.text, "now");
        let kept = std::fs::read_dir(service.entries.as_std_path())
            .unwrap()
            .flatten()
            .find(|entry| entry.file_name().to_string_lossy().contains(".broken-"))
            .expect("the newer entry is kept");
        assert_eq!(std::fs::read_to_string(kept.path()).unwrap(), text);
    }

    #[test]
    fn running_marker_becomes_unclean_and_clean_marker_round_trips() {
        let temp = tempfile::tempdir().unwrap();
        let root = VfsPath::new(temp.path().to_string_lossy().as_ref()).unwrap();
        let first = RecoveryService::start(&root, "test", false).unwrap();
        assert_eq!(first.startup().previous_exit, SessionExitState::Unknown);
        let second = RecoveryService::start(&root, "test", false).unwrap();
        assert_eq!(second.startup().previous_exit, SessionExitState::Unclean);
        second.mark_clean().unwrap();
        let third = RecoveryService::start(&root, "test", true).unwrap();
        assert_eq!(third.startup().previous_exit, SessionExitState::Clean);
        assert!(third.startup().safe_mode);
    }

    proptest::proptest! {
        #[test]
        fn highest_generation_always_wins(generations in proptest::collection::vec(0_u64..1000, 1..80)) {
            let (_temp, root, service) = service();
            for generation in &generations {
                service.record(record(&root, *generation, &generation.to_string())).unwrap();
            }
            let expected = generations.into_iter().max().unwrap();
            prop_assert_eq!(service.list().unwrap()[0].buffer.generation, expected);
        }

        #[test]
        fn arbitrary_edit_save_and_discard_sequences_follow_monotonic_generation_rules(
            actions in proptest::collection::vec((0_u64..1000, 0_u8..3), 1..100),
        ) {
            let (_temp, root, service) = service();
            let id = recovery_id(&root, "score.ly");
            let mut current: Option<u64> = None;
            let mut tombstone: Option<u64> = None;

            for (generation, action) in actions {
                match action {
                    0 => {
                        service
                            .record(record(&root, generation, &generation.to_string()))
                            .unwrap();
                        let blocked = tombstone.is_some_and(|saved| saved >= generation)
                            || current.is_some_and(|existing| existing >= generation);
                        if !blocked {
                            current = Some(generation);
                        }
                    }
                    1 => {
                        service.mark_saved(&root, "score.ly", generation).unwrap();
                        tombstone = Some(tombstone.map_or(generation, |saved| saved.max(generation)));
                        if current.is_some_and(|existing| existing <= generation) {
                            current = None;
                        }
                    }
                    _ if current.is_some() => {
                        service.discard(&id).unwrap();
                        let discarded = current.take().unwrap();
                        tombstone = Some(tombstone.map_or(discarded, |saved| saved.max(discarded)));
                    }
                    _ => {}
                }
            }

            let listed = service.list().unwrap();
            prop_assert_eq!(listed.first().map(|entry| entry.buffer.generation), current);
        }
    }
}
