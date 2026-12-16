// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which projects this user has allowed to run code, recorded **outside** every project.
//!
//! Building a score runs the Scheme inside it with the user's own permissions
//! (`docs/SECURITY-BUILD.md`), so the record that the user said yes has to live where a downloaded
//! project cannot write it: `<platform data dir>/trusted-projects.json`. Nothing read from a
//! project directory grants trust. In particular the `trust` key that earlier builds kept in
//! `<project>/.lilyforge/session.json` is neither read nor migrated: that file travels with the
//! project, so an archive could carry its own approval.
//!
//! # What identifies a project
//!
//! The canonical path of its root, as [`resolve_symlinks`] reports it: symbolic links resolved
//! and, on Windows and macOS, the spelling the filesystem stores, so two ways of typing one folder
//! are one project. The comparison is exact. Folding case here would be wrong on a case-sensitive
//! volume, and a mismatch only costs a second question.
//!
//! It follows that a moved, renamed or copied project is asked about again, that approving a folder
//! does not approve the folders inside it that are projects of their own, and that a different
//! project later put at an approved path is taken to be approved.

use std::collections::BTreeSet;

use lilycore::vfs::{resolve_symlinks, VfsPath};
use serde::{Deserialize, Serialize};

use crate::error::{ProjectError, Result};
use crate::session::quarantine_file;

/// The file, inside the platform data directory, that lists the approved project roots.
pub const TRUST_FILE: &str = "trusted-projects.json";

/// Whether the user has allowed a project to run its code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TrustLevel {
    /// Building requires confirmation before anything is spawned.
    #[default]
    Untrusted,
    /// Confirmed by the user at least once; `lilybuild` may build without asking again.
    Trusted,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct TrustedProjects {
    roots: BTreeSet<String>,
}

/// The user's list of approved projects.
///
/// Holds no state of its own: every call reads the file again, so the IDE and the command line see
/// each other's approvals without being restarted.
#[derive(Debug, Clone)]
pub struct TrustStore {
    path: VfsPath,
}

impl TrustStore {
    /// The store kept in `data_dir`, the platform data directory
    /// (`lilycore::config::ConfigDirs::data_dir`). Never a directory inside a project.
    #[must_use]
    pub fn under(data_dir: &VfsPath) -> Self {
        Self {
            path: data_dir
                .join(TRUST_FILE)
                .unwrap_or_else(|_| data_dir.clone()),
        }
    }

    /// Whether the user has approved the project at `root`.
    ///
    /// Anything short of a readable list naming it is [`TrustLevel::Untrusted`].
    #[must_use]
    pub fn level(&self, root: &VfsPath) -> TrustLevel {
        match self.read() {
            Ok(trusted) if trusted.roots.contains(identity(root).as_str()) => TrustLevel::Trusted,
            Ok(_) => TrustLevel::Untrusted,
            Err(error) => {
                tracing::warn!(%error, "cannot read the trusted projects; treating this one as untrusted");
                TrustLevel::Untrusted
            }
        }
    }

    /// Record the user's approval of the project at `root`.
    ///
    /// Call this only for a confirmation the user actually gave.
    ///
    /// # Errors
    ///
    /// [`ProjectError::TrustStoreFailed`] if the list exists and cannot be read, in which case it
    /// is left alone rather than overwritten, or if it cannot be written.
    pub fn grant(&self, root: &VfsPath) -> Result<()> {
        let mut trusted = self.read()?;
        if !trusted.roots.insert(identity(root).as_str().to_owned()) {
            return Ok(());
        }
        let json = serde_json::to_string_pretty(&trusted).unwrap_or_else(|_| "{}".to_owned());
        lilycore::config::write_atomic(&self.path, &json)
            .map_err(|source| self.failed(std::io::Error::other(source.to_string())))
    }

    /// A missing list is empty. A list that does not parse is set aside and counts as empty.
    fn read(&self) -> Result<TrustedProjects> {
        match std::fs::read(self.path.as_std_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_else(|error| {
                tracing::warn!(%error, "the list of trusted projects is corrupt; quarantining it");
                quarantine_file(&self.path);
                TrustedProjects::default()
            })),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Ok(TrustedProjects::default())
            }
            Err(error) => Err(self.failed(error)),
        }
    }

    fn failed(&self, source: std::io::Error) -> ProjectError {
        ProjectError::TrustStoreFailed {
            path: self.path.clone(),
            source,
        }
    }
}

/// The path a project is remembered under. A volume that cannot be canonicalised (some Windows
/// virtual drives) keeps the path as it was opened.
fn identity(root: &VfsPath) -> VfsPath {
    resolve_symlinks(root).unwrap_or_else(|_| root.clone())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::session::{SessionState, SESSION_DIR};

    /// A temporary directory holding a `data` directory and the projects a test creates.
    struct Fixture {
        _dir: tempfile::TempDir,
        base: VfsPath,
    }

    impl Fixture {
        fn new() -> Self {
            let dir = tempfile::tempdir().expect("tempdir");
            let base =
                VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8 tmp path"))
                    .expect("absolute");
            Self { _dir: dir, base }
        }

        fn project(&self, name: &str) -> VfsPath {
            let root = self.base.join(name).unwrap();
            std::fs::create_dir_all(root.as_std_path()).unwrap();
            root
        }

        fn store(&self) -> TrustStore {
            TrustStore::under(&self.base.join("data").unwrap())
        }
    }

    #[test]
    fn a_project_nobody_approved_is_untrusted() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        assert_eq!(fixture.store().level(&root), TrustLevel::Untrusted);
    }

    #[test]
    fn an_approval_is_remembered_outside_the_project() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        fixture.store().grant(&root).unwrap();
        fixture.store().grant(&root).unwrap();

        assert_eq!(fixture.store().level(&root), TrustLevel::Trusted);
        assert_eq!(
            std::fs::read_dir(root.as_std_path()).unwrap().count(),
            0,
            "approving a project must not write anything into it"
        );
    }

    /// The attack this module exists to stop: a project that arrives already approved.
    #[test]
    fn nothing_a_project_ships_can_approve_it() {
        let fixture = Fixture::new();
        let root = fixture.project("downloaded");
        let session_dir = root.join(SESSION_DIR).unwrap();
        std::fs::create_dir_all(session_dir.as_std_path()).unwrap();
        std::fs::write(
            session_dir.join("session.json").unwrap().as_std_path(),
            r#"{"trust":"trusted","last_profile":"preview"}"#,
        )
        .unwrap();
        let forged = format!(r#"{{"roots":["{root}"]}}"#);
        std::fs::write(session_dir.join(TRUST_FILE).unwrap().as_std_path(), &forged).unwrap();
        std::fs::write(root.join(TRUST_FILE).unwrap().as_std_path(), &forged).unwrap();

        assert_eq!(fixture.store().level(&root), TrustLevel::Untrusted);

        // The rest of an old session file still loads, and saving it drops the old key.
        let (state, diagnostic) = SessionState::load(&root);
        assert!(diagnostic.is_none());
        assert_eq!(state.last_profile.as_deref(), Some("preview"));
        state.save(&root).unwrap();
        let saved =
            std::fs::read_to_string(session_dir.join("session.json").unwrap().as_std_path())
                .unwrap();
        assert!(!saved.contains("trust"), "{saved}");
    }

    #[test]
    fn approval_does_not_follow_a_copy_or_reach_a_nested_project() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        let copy = fixture.project("score-copy");
        let nested = fixture.project("score/inside");
        fixture.store().grant(&root).unwrap();

        assert_eq!(fixture.store().level(&copy), TrustLevel::Untrusted);
        assert_eq!(fixture.store().level(&nested), TrustLevel::Untrusted);
        assert_eq!(
            fixture.store().level(&fixture.base),
            TrustLevel::Untrusted,
            "nor the folder around it"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_names_the_project_it_points_to() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        let other = fixture.project("other");
        let link = fixture.base.join("link").unwrap();
        std::os::unix::fs::symlink(root.as_std_path(), link.as_std_path()).unwrap();

        fixture.store().grant(&link).unwrap();
        assert_eq!(fixture.store().level(&root), TrustLevel::Trusted);

        // Pointed elsewhere, the same link is no longer approved.
        std::fs::remove_file(link.as_std_path()).unwrap();
        std::os::unix::fs::symlink(other.as_std_path(), link.as_std_path()).unwrap();
        assert_eq!(fixture.store().level(&link), TrustLevel::Untrusted);
    }

    /// Both default filesystems here keep one spelling and answer to any: approving a folder
    /// opened as `SCORE` must cover it opened as `Score`.
    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn another_spelling_of_the_same_folder_is_the_same_project() {
        let fixture = Fixture::new();
        let root = fixture.project("Score");
        let shouted = fixture.base.join("SCORE").unwrap();
        // A case-sensitive volume is possible on both systems; there the two are different.
        if !shouted.as_std_path().exists() {
            return;
        }
        fixture.store().grant(&shouted).unwrap();
        assert_eq!(fixture.store().level(&root), TrustLevel::Trusted);
    }

    #[test]
    fn a_corrupt_list_approves_nothing_and_does_not_block_a_new_approval() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        let data = fixture.project("data");
        std::fs::write(data.join(TRUST_FILE).unwrap().as_std_path(), b"{ not json").unwrap();

        assert_eq!(fixture.store().level(&root), TrustLevel::Untrusted);
        fixture.store().grant(&root).unwrap();
        assert_eq!(fixture.store().level(&root), TrustLevel::Trusted);
    }

    #[test]
    fn an_unreadable_list_is_not_overwritten() {
        let fixture = Fixture::new();
        let root = fixture.project("score");
        // A directory where the file should be: unreadable on every platform, without relying on
        // permission bits that an administrator account ignores.
        let blocker = fixture.project(&format!("data/{TRUST_FILE}"));

        assert_eq!(fixture.store().level(&root), TrustLevel::Untrusted);
        assert!(fixture.store().grant(&root).is_err());
        assert!(blocker.as_std_path().is_dir());
    }
}
