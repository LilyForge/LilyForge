// SPDX-License-Identifier: MIT OR Apache-2.0

//! Session state: what a user had open, persisted atomically and disposably.
//!
//! Two files, both real disk I/O rather than [`lilycore::vfs::FileSystem`] — a session belongs to
//! a machine's real filesystem in a way a project's source files, addressable through the shared
//! [`lilycore::vfs::Vfs`], do not — and both built on [`lilycore::config::write_atomic`] rather
//! than a second hand-rolled temp-file-and-rename, for the same reason `docs/PROJECTS.md` gives for
//! reusing `ignore`'s pattern engine: getting atomicity right is exactly the kind of small,
//! completely specified thing that is subtly wrong when duplicated.
//!
//! - `<project root>/.lilyforge/session.json` — [`SessionState`]: open files, cursor and
//!   selection per file, the last build profile and entry point, and an opaque `layout` value this
//!   crate never interprets (`docs/PROJECTS.md` — the panel layout is the IDE shell's, and giving
//!   it a shape here would be domain logic leaking the wrong way).
//! - `<platform data dir>/recent-projects.json` — [`RecentProjects`], bounded and de-duplicated.

use std::time::Duration;

use camino::Utf8PathBuf;
use lilycore::diagnostic::{CodeProducer, Diagnostic, DiagnosticCode, DiagnosticSource, Severity};
use lilycore::id::FileId;
use lilycore::span::{Span, TextSize};
use lilycore::vfs::VfsPath;
use serde::{Deserialize, Serialize};

use crate::error::{ProjectError, Result};

/// `LF4001` — the session file existed but could not be read back as [`SessionState`].
pub const SESSION_CORRUPT: DiagnosticCode = DiagnosticCode::new(CodeProducer::LilyProject, 4001);

/// The subdirectory of a project root that holds session state. Always [`crate::model::FileRole::Excluded`]
/// from the file index, and added to the project's `.gitignore` by `project init`.
pub const SESSION_DIR: &str = ".lilyforge";
const SESSION_FILE: &str = "session.json";
const RECENTS_FILE: &str = "recent-projects.json";
const MAX_RECENTS: usize = 20;
const MAX_BROKEN_SIBLINGS: usize = 5;

/// How often a caller should call [`SessionState::save`] at most. `lilyproject` has no event loop
/// of its own to debounce with, so this is a documented budget rather than an enforced one — the
/// same shape as `lilycore::config::WatcherConfig` publishing its debounce as a plain value.
pub const SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

/// A zero-based cursor position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CursorPosition {
    /// Zero-based line.
    pub line: u32,
    /// Zero-based column, in an encoding the caller is responsible for keeping consistent
    /// (`docs/POSITION-ENCODING.md` — this crate never converts between encodings itself).
    pub column: u32,
}

/// One open file's editor state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenFile {
    /// Its path, relative to the project root, so the session survives the project moving.
    pub path: Utf8PathBuf,
    /// The cursor position.
    pub cursor: CursorPosition,
    /// The selection, when there is one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub selection: Option<(CursorPosition, CursorPosition)>,
    /// The vertical scroll offset, in lines.
    #[serde(default)]
    pub scroll_line: u32,
}

/// Per-project session state.
///
/// Travels with the project, so nothing here is a security decision: whether the project may run
/// its code is [`crate::trust::TrustStore`]'s, kept in the user's own data directory.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionState {
    /// Every open file, in tab order.
    pub open_files: Vec<OpenFile>,
    /// The active file, relative to the project root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_file: Option<Utf8PathBuf>,
    /// The panel layout. Never interpreted here.
    #[serde(skip_serializing_if = "serde_json::Value::is_null")]
    pub layout: serde_json::Value,
    /// The last build profile used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_profile: Option<String>,
    /// The last entry point used, relative to the project root.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_entry_point: Option<Utf8PathBuf>,
}

impl SessionState {
    /// Load the session state for the project at `root`.
    ///
    /// A missing file is not a problem: the default state, silently. A file that exists but
    /// cannot be read or does not parse as [`SessionState`] is quarantined and reported at
    /// [`Severity::Warning`] — losing cursor positions must never prevent opening a project.
    #[must_use]
    pub fn load(root: &VfsPath) -> (Self, Option<Diagnostic>) {
        let path = session_path(root);
        let std_path = path.as_std_path();
        if !std_path.exists() {
            return (Self::default(), None);
        }

        if let Some(state) = std::fs::read_to_string(std_path)
            .ok()
            .and_then(|text| serde_json::from_str::<Self>(&text).ok())
        {
            (state, None)
        } else {
            quarantine_file(&path);
            (Self::default(), Some(corrupt_session_diagnostic(&path)))
        }
    }

    /// Persist this state to `<root>/.lilyforge/session.json`, atomically.
    ///
    /// # Errors
    ///
    /// [`ProjectError::SessionWriteFailed`] if the write did not complete.
    pub fn save(&self, root: &VfsPath) -> Result<()> {
        let path = session_path(root);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent.as_std_path());
        }
        let json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned());
        lilycore::config::write_atomic(&path, &json).map_err(|source| {
            ProjectError::SessionWriteFailed {
                path,
                source: std::io::Error::other(source.to_string()),
            }
        })
    }
}

fn session_path(root: &VfsPath) -> VfsPath {
    root.join(SESSION_DIR)
        .and_then(|dir| dir.join(SESSION_FILE))
        .unwrap_or_else(|_| root.clone())
}

fn corrupt_session_diagnostic(path: &VfsPath) -> Diagnostic {
    tracing::warn!(path = %lilycore::obs::redact_path(path, None), "session file is corrupt; quarantining it");
    Diagnostic {
        severity: Severity::Warning,
        code: SESSION_CORRUPT,
        message: format!("{path} could not be read as session state and was quarantined"),
        primary: Span::empty(FileId::from_raw(0), TextSize::ZERO),
        related: Vec::new(),
        source: DiagnosticSource::LilyProject,
        fixes: Vec::new(),
        tags: Vec::new(),
    }
}

/// One entry in the recent-projects list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecentProject {
    /// The project's root.
    pub root: Utf8PathBuf,
    /// When it was last opened, as Unix milliseconds.
    pub last_opened_unix_ms: u64,
}

/// The user-level recent-projects list, bounded and de-duplicated by canonical path.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecentProjects {
    /// Most recently opened first.
    pub entries: Vec<RecentProject>,
}

impl RecentProjects {
    /// Load the list from the platform data directory, pruning entries whose directory no longer
    /// exists.
    #[must_use]
    pub fn load(data_dir: &VfsPath) -> Self {
        let path = recents_path(data_dir);
        let mut loaded: Self = match std::fs::read_to_string(path.as_std_path()) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|_| {
                quarantine_file(&path);
                Self::default()
            }),
            Err(_) => Self::default(),
        };
        loaded
            .entries
            .retain(|entry| std::path::Path::new(entry.root.as_str()).exists());
        loaded
    }

    /// Record `root` as just opened: moved to the front, de-duplicated, bounded to 20 entries.
    pub fn record(&mut self, root: &Utf8PathBuf, now_unix_ms: u64) {
        self.entries.retain(|entry| &entry.root != root);
        self.entries.insert(
            0,
            RecentProject {
                root: root.clone(),
                last_opened_unix_ms: now_unix_ms,
            },
        );
        self.entries.truncate(MAX_RECENTS);
    }

    /// Persist the list, atomically.
    ///
    /// # Errors
    ///
    /// [`ProjectError::SessionWriteFailed`] if the write did not complete.
    pub fn save(&self, data_dir: &VfsPath) -> Result<()> {
        let _ = std::fs::create_dir_all(data_dir.as_std_path());
        let path = recents_path(data_dir);
        let json = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_owned());
        lilycore::config::write_atomic(&path, &json).map_err(|source| {
            ProjectError::SessionWriteFailed {
                path,
                source: std::io::Error::other(source.to_string()),
            }
        })
    }
}

fn recents_path(data_dir: &VfsPath) -> VfsPath {
    data_dir
        .join(RECENTS_FILE)
        .unwrap_or_else(|_| data_dir.clone())
}

pub(crate) fn quarantine_file(path: &VfsPath) {
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let name = format!(
        "{}.broken-{timestamp}",
        path.file_name().unwrap_or("state.json")
    );
    if let Some(target) = path.parent().and_then(|parent| parent.join(name).ok()) {
        if std::fs::rename(path.as_std_path(), target.as_std_path()).is_ok() {
            prune_broken_siblings(path);
        }
    }
}

fn prune_broken_siblings(path: &VfsPath) {
    let Some(parent) = path.parent() else { return };
    let prefix = format!("{}.broken-", path.file_name().unwrap_or("state.json"));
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

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn temp_root() -> (tempfile::TempDir, VfsPath) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8 tmp path"))
            .expect("absolute");
        (dir, path)
    }

    #[test]
    fn loading_with_no_session_file_yields_the_default_and_no_diagnostic() {
        let (_dir, root) = temp_root();
        let (state, diagnostic) = SessionState::load(&root);
        assert_eq!(state, SessionState::default());
        assert!(diagnostic.is_none());
    }

    #[test]
    fn save_then_load_round_trips() {
        let (_dir, root) = temp_root();
        std::fs::create_dir_all(root.as_std_path().join(SESSION_DIR)).unwrap();
        let mut state = SessionState::default();
        state.open_files.push(OpenFile {
            path: Utf8PathBuf::from("score.ly"),
            cursor: CursorPosition { line: 3, column: 7 },
            selection: None,
            scroll_line: 0,
        });
        state.active_file = Some(Utf8PathBuf::from("score.ly"));
        state.save(&root).unwrap();

        let (loaded, diagnostic) = SessionState::load(&root);
        assert!(diagnostic.is_none());
        assert_eq!(loaded, state);
    }

    #[test]
    fn a_corrupt_session_file_is_quarantined_and_reported() {
        let (_dir, root) = temp_root();
        let session_dir = root.as_std_path().join(SESSION_DIR);
        std::fs::create_dir_all(&session_dir).unwrap();
        std::fs::write(session_dir.join(SESSION_FILE), b"{ not json").unwrap();

        let (state, diagnostic) = SessionState::load(&root);
        assert_eq!(state, SessionState::default());
        assert!(diagnostic.is_some());
        assert!(!session_dir.join(SESSION_FILE).exists());
        assert!(std::fs::read_dir(session_dir)
            .unwrap()
            .flatten()
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("session.json.broken-")));
    }

    #[test]
    fn a_truncated_valid_json_file_of_the_wrong_shape_is_also_discarded() {
        let (_dir, root) = temp_root();
        let session_dir = root.as_std_path().join(SESSION_DIR);
        std::fs::create_dir_all(&session_dir).unwrap();
        std::fs::write(session_dir.join(SESSION_FILE), b"[1, 2, 3]").unwrap();

        let (state, diagnostic) = SessionState::load(&root);
        assert_eq!(state, SessionState::default());
        assert!(diagnostic.is_some());
    }

    #[test]
    fn recent_projects_is_bounded_and_deduplicated() {
        let mut recents = RecentProjects::default();
        for i in 0..(MAX_RECENTS + 5) {
            recents.record(&Utf8PathBuf::from(format!("/proj-{i}")), i as u64);
        }
        assert_eq!(recents.entries.len(), MAX_RECENTS);
        assert_eq!(
            recents.entries[0].root,
            Utf8PathBuf::from(format!("/proj-{}", MAX_RECENTS + 4))
        );

        recents.record(&Utf8PathBuf::from("/proj-3"), 999);
        assert_eq!(recents.entries[0].root, Utf8PathBuf::from("/proj-3"));
        assert_eq!(
            recents
                .entries
                .iter()
                .filter(|e| e.root == "/proj-3")
                .count(),
            1
        );
    }

    #[test]
    fn recent_projects_prunes_vanished_directories_on_load() {
        let (_dir, root) = temp_root();
        let vanished = root.join("gone").unwrap();
        let mut recents = RecentProjects::default();
        recents.record(&Utf8PathBuf::from(root.as_str()), 1);
        recents.record(&Utf8PathBuf::from(vanished.as_str()), 2);
        recents.save(&root).unwrap();

        let loaded = RecentProjects::load(&root);
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].root, Utf8PathBuf::from(root.as_str()));
    }
}
