// SPDX-License-Identifier: MIT OR Apache-2.0

//! Writing several files as one change: every base checked, every file staged, then the set
//! committed — and, if any step of the commit fails, every file already replaced restored.
//!
//! # What is and is not atomic
//!
//! [`crate::config::write_atomic`] makes *one* file old-or-new against a crash. No portable
//! filesystem API does the same for several files: there is no multi-rename transaction on
//! Windows, macOS or Linux. [`commit_file_set`] therefore gives the strongest guarantee that can be
//! kept portably, and states it exactly:
//!
//! 1. **Verification** — every target is compared with what the caller planned against (its
//!    revision, or its absence), and so is every **guard**: a file the change was derived from but
//!    does not write. Any mismatch returns [`FileSetError::Stale`] and **nothing is touched**.
//! 2. **Staging** — missing directories are created and every new content is written to a flushed
//!    temporary sibling of its target. A failure returns [`FileSetError::Staging`] after removing
//!    the temporaries and the directories it created: **nothing is changed**.
//! 3. **Pre-commit verification** — once everything is staged, every target and guard is verified
//!    again, immediately before the first rename, because staging takes time during which another
//!    writer may have changed them. A mismatch removes the temporaries and created directories and
//!    returns [`FileSetError::Stale`] with `pre_commit: true`: **nothing is changed**.
//! 4. **Commit** — each temporary replaces its target by rename, which is atomic per file. A file
//!    planned as new is committed without replacing anything that has appeared at its path since
//!    verification. If a rename fails, every target already replaced is **rolled back** to its
//!    original bytes (held in memory since verification), created files are removed and created
//!    directories removed when empty; [`FileSetError::Commit`] reports whether that restoration
//!    completed, and names every path it could not restore. A partial state is never silent.
//! 5. After a successful commit the caller holds a [`CommittedSet`], which can still be
//!    [`CommittedSet::rollback`]ed — so that a later step that fails (an editor buffer that changed
//!    while the files were being written) can undo the files too.
//!
//! Two things are **not** protected against:
//!
//! - **A stop during step 4.** If the process or the machine stops between renames, each file is
//!   old or new, never torn, but the set may be mixed; nothing is journalled for recovery.
//! - **A concurrent writer after step 3.** Portable filesystems have no compare-and-swap rename,
//!   let alone one over several files. Another process may still change an *existing* target, or a
//!   guard, between the pre-commit verification and that target's own rename (or, for a later
//!   target, while earlier ones are renamed); that change is then replaced (or, for a guard, not
//!   noticed). The window is the duration of the renames, not of staging. A file planned as new is
//!   the exception: its rename refuses to replace anything, so a racing creator makes the commit
//!   fail and roll back instead.
//!
//! Rollback restores only files whose content is still exactly what this commit wrote, so it never
//! overwrites a change someone else made in between.

use std::path::Path;

use camino::Utf8Path;

use crate::error::{CoreError, IoOperation};
use crate::vfs::VfsPath;

/// What a target must be before the set is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Expectation {
    /// It must not exist.
    Absent,
    /// It must exist with this revision, as the caller's revision function computes it.
    Revision(String),
}

/// One file to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// The target.
    pub path: VfsPath,
    /// What it must be now.
    pub expected: Expectation,
    /// What it becomes.
    pub contents: Vec<u8>,
}

/// A file the change was derived from but does not write: it must still be what it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileGuard {
    /// The file.
    pub path: VfsPath,
    /// What it must be, at both verifications.
    pub expected: Expectation,
}

/// Why a target failed verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleReason {
    /// It was planned as new and exists now.
    ExistsNow,
    /// It was planned against content and cannot be read now.
    Unreadable,
    /// Its content changed.
    Changed,
    /// It was planned against content and does not exist now.
    Missing,
    /// The same path appears twice in one set, as targets or guards.
    Duplicate,
}

/// Whether a rollback put every file back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rollback {
    /// Every committed file holds its original content again, every created file is gone.
    Restored,
    /// These paths could not be restored — changed again by someone else, or a write or removal
    /// failed — and are in an unknown state the caller must report.
    Incomplete {
        /// The paths not restored.
        unrestored: Vec<VfsPath>,
    },
}

/// Why a set was not written.
#[derive(Debug, thiserror::Error)]
pub enum FileSetError {
    /// A target or guard is not what the caller planned against. Nothing was changed.
    #[error("{path} is not what the change was planned against ({reason:?})")]
    Stale {
        /// The target or guard.
        path: VfsPath,
        /// How it differs.
        reason: StaleReason,
        /// Whether it was found by the pre-commit verification, after staging: a writer raced
        /// this one, rather than the caller's plan being old.
        pre_commit: bool,
    },
    /// Staging a target failed. Nothing was changed.
    #[error("cannot prepare {path}")]
    Staging {
        /// The target.
        path: VfsPath,
        /// The failure.
        #[source]
        error: Box<CoreError>,
    },
    /// Replacing a target failed after others had been replaced; they were rolled back.
    #[error("cannot write {path}; the files already written were rolled back: {rollback:?}")]
    Commit {
        /// The target whose replacement failed.
        path: VfsPath,
        /// The failure.
        #[source]
        error: Box<CoreError>,
        /// Whether the rollback restored everything.
        rollback: Rollback,
    },
}

/// A committed set, kept so that it can still be undone.
#[derive(Debug)]
#[must_use = "a committed set is either kept (dropped) or rolled back"]
pub struct CommittedSet {
    entries: Vec<Committed>,
    created_directories: Vec<VfsPath>,
}

#[derive(Debug)]
struct Committed {
    path: VfsPath,
    original: Option<Vec<u8>>,
    written: Vec<u8>,
}

impl CommittedSet {
    /// The paths written, in the order given.
    #[must_use]
    pub fn paths(&self) -> Vec<&VfsPath> {
        self.entries.iter().map(|entry| &entry.path).collect()
    }

    /// Undo the commit: restore every file whose content is still what was written, remove every
    /// created file, and remove every created directory left empty.
    #[must_use]
    pub fn rollback(self, temporary_prefix: &str) -> Rollback {
        restore(
            &self.entries,
            &self.created_directories,
            temporary_prefix,
            None,
        )
    }
}

/// Test-only interruptions, by the zero-based index of the change they fail on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fault {
    Stage(usize),
    Commit(usize),
    Restore(usize),
}

/// Test-only seams: a fault to inject, and actions run at the two moments a concurrent writer
/// matters — after staging (before the pre-commit verification), and just before a target's
/// rename. Production passes [`Hooks::NONE`].
#[derive(Clone, Copy)]
struct Hooks<'a> {
    fault: Option<Fault>,
    after_staging: Option<&'a dyn Fn()>,
    before_rename: Option<&'a dyn Fn(usize)>,
}

impl Hooks<'_> {
    const NONE: Hooks<'static> = Hooks {
        fault: None,
        after_staging: None,
        before_rename: None,
    };
}

/// Write `changes` as one set, provided every one of `guards` is still what it was. See this
/// module's documentation for the exact guarantee.
///
/// `revision` computes the fingerprint an [`Expectation::Revision`] is compared with.
/// `temporary_prefix` names the staged siblings, so a file watcher can recognise them.
///
/// # Errors
///
/// [`FileSetError::Stale`] and [`FileSetError::Staging`] with nothing changed;
/// [`FileSetError::Commit`] with every change rolled back as far as [`Rollback`] reports.
pub fn commit_file_set(
    changes: &[FileChange],
    guards: &[FileGuard],
    revision: &dyn Fn(&[u8]) -> String,
    temporary_prefix: &str,
) -> Result<CommittedSet, FileSetError> {
    commit_with_hooks(changes, guards, revision, temporary_prefix, Hooks::NONE)
}

/// Compare one path with what it must be; the bytes read, for an existing file.
fn verify_one(
    path: &VfsPath,
    expected: &Expectation,
    revision: &dyn Fn(&[u8]) -> String,
    pre_commit: bool,
) -> Result<Option<Vec<u8>>, FileSetError> {
    let stale = |reason| FileSetError::Stale {
        path: path.clone(),
        reason,
        pre_commit,
    };
    match expected {
        Expectation::Absent => {
            if std::fs::symlink_metadata(path.as_std_path()).is_ok() {
                return Err(stale(StaleReason::ExistsNow));
            }
            Ok(None)
        }
        Expectation::Revision(expected) => match std::fs::read(path.as_std_path()) {
            Ok(bytes) if revision(&bytes) == *expected => Ok(Some(bytes)),
            Ok(_) => Err(stale(StaleReason::Changed)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                Err(stale(StaleReason::Missing))
            }
            Err(_) => Err(stale(StaleReason::Unreadable)),
        },
    }
}

/// Verify every change and guard; the originals of the changes, in order.
fn verify_all(
    changes: &[FileChange],
    guards: &[FileGuard],
    revision: &dyn Fn(&[u8]) -> String,
    pre_commit: bool,
) -> Result<Vec<Option<Vec<u8>>>, FileSetError> {
    let paths: Vec<&VfsPath> = changes
        .iter()
        .map(|change| &change.path)
        .chain(guards.iter().map(|guard| &guard.path))
        .collect();
    for (index, path) in paths.iter().enumerate() {
        if paths[..index].contains(path) {
            return Err(FileSetError::Stale {
                path: (*path).clone(),
                reason: StaleReason::Duplicate,
                pre_commit,
            });
        }
    }
    let originals = changes
        .iter()
        .map(|change| verify_one(&change.path, &change.expected, revision, pre_commit))
        .collect::<Result<Vec<_>, _>>()?;
    for guard in guards {
        verify_one(&guard.path, &guard.expected, revision, pre_commit)?;
    }
    Ok(originals)
}

fn io(operation: IoOperation, path: &Path, error: std::io::Error) -> CoreError {
    CoreError::io(
        operation,
        Utf8Path::from_path(path).map_or_else(
            || path.to_string_lossy().into_owned().into(),
            Utf8Path::to_path_buf,
        ),
        error,
    )
}

fn injected(path: &VfsPath) -> CoreError {
    CoreError::io(
        IoOperation::Write,
        path.as_utf8_path(),
        std::io::Error::other("injected file-set interruption"),
    )
}

#[allow(clippy::too_many_lines)] // Verify, stage, verify, commit: phases whose failures share cleanup.
fn commit_with_hooks(
    changes: &[FileChange],
    guards: &[FileGuard],
    revision: &dyn Fn(&[u8]) -> String,
    temporary_prefix: &str,
    hooks: Hooks<'_>,
) -> Result<CommittedSet, FileSetError> {
    let fault = hooks.fault;
    // 1. Verify.
    verify_all(changes, guards, revision, false)?;

    // 2. Stage.
    let mut created_directories: Vec<VfsPath> = Vec::new();
    let mut staged: Vec<tempfile::NamedTempFile> = Vec::with_capacity(changes.len());
    for (index, change) in changes.iter().enumerate() {
        let outcome = (|| -> Result<tempfile::NamedTempFile, CoreError> {
            if fault == Some(Fault::Stage(index)) {
                return Err(injected(&change.path));
            }
            let parent = change.path.parent().unwrap_or_else(|| change.path.clone());
            let mut missing = Vec::new();
            let mut cursor = Some(parent.clone());
            while let Some(directory) = cursor {
                if std::fs::symlink_metadata(directory.as_std_path()).is_ok() {
                    break;
                }
                cursor = directory.parent();
                missing.push(directory);
            }
            for directory in missing.iter().rev() {
                std::fs::create_dir(directory.as_std_path())
                    .map_err(|error| io(IoOperation::CreateDir, directory.as_std_path(), error))?;
                created_directories.push(directory.clone());
            }
            let prefix = format!(
                "{temporary_prefix}{}.",
                change.path.file_name().unwrap_or("file")
            );
            let mut temporary = tempfile::Builder::new()
                .prefix(&prefix)
                .suffix(".tmp")
                .tempfile_in(parent.as_std_path())
                .map_err(|error| io(IoOperation::Create, parent.as_std_path(), error))?;
            std::io::Write::write_all(&mut temporary, &change.contents)
                .map_err(|error| io(IoOperation::Write, temporary.path(), error))?;
            if let Ok(metadata) = std::fs::metadata(change.path.as_std_path()) {
                temporary
                    .as_file()
                    .set_permissions(metadata.permissions())
                    .map_err(|error| io(IoOperation::Write, temporary.path(), error))?;
            }
            temporary
                .as_file()
                .sync_all()
                .map_err(|error| io(IoOperation::Sync, temporary.path(), error))?;
            Ok(temporary)
        })();
        match outcome {
            Ok(temporary) => staged.push(temporary),
            Err(error) => {
                drop(staged);
                remove_created_directories(&created_directories);
                return Err(FileSetError::Staging {
                    path: change.path.clone(),
                    error: Box::new(error),
                });
            }
        }
    }

    // 3. Verify again, now that staging is done and immediately before the first rename. The
    // originals kept for rollback are the ones read here, the latest known.
    if let Some(after_staging) = hooks.after_staging {
        after_staging();
    }
    let originals = match verify_all(changes, guards, revision, true) {
        Ok(originals) => originals,
        Err(stale) => {
            drop(staged);
            remove_created_directories(&created_directories);
            return Err(stale);
        }
    };

    // 4. Commit.
    let mut committed: Vec<Committed> = Vec::with_capacity(changes.len());
    let mut remaining = staged.into_iter();
    for (index, (change, original)) in changes.iter().zip(originals).enumerate() {
        let Some(temporary) = remaining.next() else {
            break;
        };
        if let Some(before_rename) = hooks.before_rename {
            before_rename(index);
        }
        let outcome = if fault == Some(Fault::Commit(index)) {
            drop(temporary);
            Err(injected(&change.path))
        } else if original.is_some() {
            crate::config::persist_temporary(temporary, &change.path).map_err(|error| {
                CoreError::io(IoOperation::Rename, change.path.as_utf8_path(), error.error)
            })
        } else {
            temporary
                .persist_noclobber(change.path.as_std_path())
                .map(|_| ())
                .map_err(|error| {
                    CoreError::io(IoOperation::Rename, change.path.as_utf8_path(), error.error)
                })
        };
        if let Err(error) = outcome {
            drop(remaining);
            let rollback = restore(&committed, &created_directories, temporary_prefix, None);
            return Err(FileSetError::Commit {
                path: change.path.clone(),
                error: Box::new(error),
                rollback,
            });
        }
        committed.push(Committed {
            path: change.path.clone(),
            original,
            written: change.contents.clone(),
        });
    }

    #[cfg(unix)]
    for entry in &committed {
        if let Some(parent) = entry.path.parent() {
            if let Ok(directory) = std::fs::File::open(parent.as_std_path()) {
                if let Err(error) = directory.sync_all() {
                    tracing::warn!(directory = %parent, %error, "could not flush the directory entry");
                }
            }
        }
    }

    Ok(CommittedSet {
        entries: committed,
        created_directories,
    })
}

fn restore(
    entries: &[Committed],
    created_directories: &[VfsPath],
    temporary_prefix: &str,
    fault: Option<Fault>,
) -> Rollback {
    let mut unrestored = Vec::new();
    for (index, entry) in entries.iter().enumerate().rev() {
        let still_ours =
            std::fs::read(entry.path.as_std_path()).is_ok_and(|current| current == entry.written);
        if !still_ours || fault == Some(Fault::Restore(index)) {
            unrestored.push(entry.path.clone());
            continue;
        }
        let restored = match &entry.original {
            Some(bytes) => {
                crate::config::write_atomic_bytes_with_prefix(&entry.path, bytes, temporary_prefix)
                    .is_ok()
            }
            None => std::fs::remove_file(entry.path.as_std_path()).is_ok(),
        };
        if !restored {
            unrestored.push(entry.path.clone());
        }
    }
    remove_created_directories(created_directories);
    if unrestored.is_empty() {
        Rollback::Restored
    } else {
        unrestored.reverse();
        Rollback::Incomplete { unrestored }
    }
}

/// Remove created directories deepest first; one that is not empty stays.
fn remove_created_directories(directories: &[VfsPath]) {
    for directory in directories.iter().rev() {
        let _ = std::fs::remove_dir(directory.as_std_path());
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn fingerprint(bytes: &[u8]) -> String {
        format!(
            "{}:{}",
            bytes.len(),
            bytes.iter().map(|byte| u64::from(*byte)).sum::<u64>()
        )
    }

    struct Scene {
        _directory: tempfile::TempDir,
        root: VfsPath,
    }

    impl Scene {
        fn new() -> Self {
            let directory = tempfile::tempdir().unwrap();
            let root = VfsPath::new(Utf8Path::from_path(directory.path()).unwrap()).unwrap();
            Self {
                _directory: directory,
                root,
            }
        }

        fn path(&self, relative: &str) -> VfsPath {
            self.root.join(relative).unwrap()
        }

        fn write(&self, relative: &str, contents: &str) {
            std::fs::write(self.path(relative).as_std_path(), contents).unwrap();
        }

        fn read(&self, relative: &str) -> Option<String> {
            std::fs::read_to_string(self.path(relative).as_std_path()).ok()
        }

        /// A modified `main.ly` and a created `parts/violin.ily`.
        fn changes(&self) -> Vec<FileChange> {
            vec![
                FileChange {
                    path: self.path("main.ly"),
                    expected: Expectation::Revision(fingerprint(b"old main")),
                    contents: b"new main".to_vec(),
                },
                FileChange {
                    path: self.path("parts/violin.ily"),
                    expected: Expectation::Absent,
                    contents: b"violin".to_vec(),
                },
            ]
        }

        /// No temporary sibling is left behind anywhere under the root.
        fn assert_no_residue(&self) {
            for entry in walk(self.root.as_std_path()) {
                let name = entry.file_name().unwrap().to_string_lossy().into_owned();
                assert!(
                    !name.starts_with(".lf-"),
                    "a staged file was left behind: {}",
                    entry.display()
                );
            }
        }
    }

    fn walk(path: &Path) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(path).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                out.extend(walk(&path));
            }
            out.push(path);
        }
        out
    }

    #[test]
    fn a_set_is_committed_with_its_new_file_and_directory() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let committed = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap();
        assert_eq!(committed.paths().len(), 2);
        assert_eq!(scene.read("main.ly").as_deref(), Some("new main"));
        assert_eq!(scene.read("parts/violin.ily").as_deref(), Some("violin"));
        scene.assert_no_residue();
    }

    #[test]
    fn a_stale_base_or_a_file_that_appeared_touches_nothing() {
        let scene = Scene::new();
        scene.write("main.ly", "edited meanwhile");
        let error = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap_err();
        assert!(
            matches!(
                error,
                FileSetError::Stale {
                    reason: StaleReason::Changed,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(scene.read("main.ly").as_deref(), Some("edited meanwhile"));
        assert!(!scene.path("parts").as_std_path().exists());

        scene.write("main.ly", "old main");
        std::fs::create_dir(scene.path("parts").as_std_path()).unwrap();
        scene.write("parts/violin.ily", "someone else's");
        let error = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap_err();
        assert!(
            matches!(
                error,
                FileSetError::Stale {
                    reason: StaleReason::ExistsNow,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
        assert_eq!(
            scene.read("parts/violin.ily").as_deref(),
            Some("someone else's")
        );
    }

    #[test]
    fn a_staging_failure_changes_nothing_and_removes_what_it_created() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let error = commit_with_hooks(
            &scene.changes(),
            &[],
            &fingerprint,
            ".lf-",
            faulted(Fault::Stage(1)),
        )
        .unwrap_err();
        assert!(matches!(error, FileSetError::Staging { .. }), "{error:?}");
        assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
        assert!(!scene.path("parts").as_std_path().exists());
        scene.assert_no_residue();

        // A real staging failure: a regular file where a directory must be created.
        scene.write("parts", "not a directory");
        let error = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap_err();
        assert!(matches!(error, FileSetError::Staging { .. }), "{error:?}");
        assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
        scene.assert_no_residue();
    }

    #[test]
    fn a_commit_failure_after_one_file_rolls_that_file_back() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let error = commit_with_hooks(
            &scene.changes(),
            &[],
            &fingerprint,
            ".lf-",
            faulted(Fault::Commit(1)),
        )
        .unwrap_err();
        let FileSetError::Commit { path, rollback, .. } = error else {
            panic!("{error:?}");
        };
        assert_eq!(path, scene.path("parts/violin.ily"));
        assert_eq!(rollback, Rollback::Restored);
        assert_eq!(
            scene.read("main.ly").as_deref(),
            Some("old main"),
            "main.ly had been replaced and was restored"
        );
        assert!(
            !scene.path("parts").as_std_path().exists(),
            "the created directory is removed"
        );
        scene.assert_no_residue();
    }

    fn faulted(fault: Fault) -> Hooks<'static> {
        Hooks {
            fault: Some(fault),
            ..Hooks::NONE
        }
    }

    #[test]
    fn a_new_file_that_appears_during_the_commit_is_not_overwritten() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let mut changes = scene.changes();
        changes[1].path = scene.path("late.ily");
        // After the pre-commit verification, just before the new file's own rename: the window the
        // no-clobber rename still covers.
        let arrive = |index: usize| {
            if index == 1 {
                scene.write("late.ily", "arrived late");
            }
        };
        let error = commit_with_hooks(
            &changes,
            &[],
            &fingerprint,
            ".lf-",
            Hooks {
                before_rename: Some(&arrive),
                ..Hooks::NONE
            },
        )
        .unwrap_err();
        let FileSetError::Commit { rollback, .. } = error else {
            panic!("{error:?}");
        };
        assert_eq!(rollback, Rollback::Restored);
        assert_eq!(scene.read("late.ily").as_deref(), Some("arrived late"));
        assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
        scene.assert_no_residue();
    }

    #[test]
    fn an_existing_target_changed_after_staging_is_caught_before_any_rename() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let race = || scene.write("main.ly", "another writer");
        let error = commit_with_hooks(
            &scene.changes(),
            &[],
            &fingerprint,
            ".lf-",
            Hooks {
                after_staging: Some(&race),
                ..Hooks::NONE
            },
        )
        .unwrap_err();
        assert!(
            matches!(
                error,
                FileSetError::Stale {
                    reason: StaleReason::Changed,
                    pre_commit: true,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(scene.read("main.ly").as_deref(), Some("another writer"));
        assert!(
            !scene.path("parts").as_std_path().exists(),
            "the directory created for staging is removed"
        );
        scene.assert_no_residue();
    }

    #[test]
    fn a_new_target_that_appears_after_staging_is_caught_before_any_rename() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let race = || scene.write("parts/violin.ily", "someone else's");
        let error = commit_with_hooks(
            &scene.changes(),
            &[],
            &fingerprint,
            ".lf-",
            Hooks {
                after_staging: Some(&race),
                ..Hooks::NONE
            },
        )
        .unwrap_err();
        assert!(
            matches!(
                error,
                FileSetError::Stale {
                    reason: StaleReason::ExistsNow,
                    pre_commit: true,
                    ..
                }
            ),
            "{error:?}"
        );
        assert_eq!(
            scene.read("main.ly").as_deref(),
            Some("old main"),
            "no target was replaced"
        );
        assert_eq!(
            scene.read("parts/violin.ily").as_deref(),
            Some("someone else's")
        );
        scene.assert_no_residue();
    }

    #[test]
    fn a_guard_is_verified_before_staging_and_again_before_the_commit() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        scene.write("definitions.ily", "\\language \"english\"");
        let guard = FileGuard {
            path: scene.path("definitions.ily"),
            expected: Expectation::Revision(fingerprint(b"\\language \"english\"")),
        };
        let absent = FileGuard {
            path: scene.path("missing.ily"),
            expected: Expectation::Absent,
        };

        // Changed before the write began.
        scene.write("definitions.ily", "\\language \"italiano\"");
        let error = commit_file_set(
            &scene.changes(),
            std::slice::from_ref(&guard),
            &fingerprint,
            ".lf-",
        )
        .unwrap_err();
        assert!(
            matches!(&error, FileSetError::Stale { path, reason: StaleReason::Changed, pre_commit: false } if *path == guard.path),
            "{error:?}"
        );

        // Changed while the targets were staged; and an include that did not exist appearing.
        scene.write("definitions.ily", "\\language \"english\"");
        for (guards, racer) in [
            (vec![guard.clone()], "definitions.ily"),
            (vec![guard.clone(), absent.clone()], "missing.ily"),
        ] {
            let race = || scene.write(racer, "changed while staging");
            let error = commit_with_hooks(
                &scene.changes(),
                &guards,
                &fingerprint,
                ".lf-",
                Hooks {
                    after_staging: Some(&race),
                    ..Hooks::NONE
                },
            )
            .unwrap_err();
            assert!(
                matches!(&error, FileSetError::Stale { path, pre_commit: true, .. } if *path == scene.path(racer)),
                "{error:?}"
            );
            assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
            assert!(!scene.path("parts").as_std_path().exists());
            scene.assert_no_residue();
            scene.write("definitions.ily", "\\language \"english\"");
            let _ = std::fs::remove_file(scene.path("missing.ily").as_std_path());
        }

        // Unchanged guards let the set through; a guard naming a target is a duplicate.
        let committed =
            commit_file_set(&scene.changes(), &[guard, absent], &fingerprint, ".lf-").unwrap();
        assert_eq!(scene.read("main.ly").as_deref(), Some("new main"));
        drop(committed);
        let duplicate = FileGuard {
            path: scene.path("main.ly"),
            expected: Expectation::Revision(fingerprint(b"new main")),
        };
        let mut again = scene.changes();
        again[0].expected = Expectation::Revision(fingerprint(b"new main"));
        again.remove(1);
        let error = commit_file_set(&again, &[duplicate], &fingerprint, ".lf-").unwrap_err();
        assert!(
            matches!(
                error,
                FileSetError::Stale {
                    reason: StaleReason::Duplicate,
                    ..
                }
            ),
            "{error:?}"
        );
    }

    #[test]
    fn a_committed_set_can_be_undone_and_undo_never_clobbers_a_later_change() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        let committed = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap();
        assert_eq!(committed.rollback(".lf-"), Rollback::Restored);
        assert_eq!(scene.read("main.ly").as_deref(), Some("old main"));
        assert!(!scene.path("parts").as_std_path().exists());

        let committed = commit_file_set(&scene.changes(), &[], &fingerprint, ".lf-").unwrap();
        scene.write("main.ly", "typed after the commit");
        let rollback = committed.rollback(".lf-");
        assert_eq!(
            rollback,
            Rollback::Incomplete {
                unrestored: vec![scene.path("main.ly")]
            }
        );
        assert_eq!(
            scene.read("main.ly").as_deref(),
            Some("typed after the commit")
        );
        assert!(!scene.path("parts/violin.ily").as_std_path().exists());
    }

    #[test]
    fn a_rollback_that_cannot_restore_names_what_it_left() {
        let scene = Scene::new();
        scene.write("main.ly", "old main");
        scene.write("second.ly", "old second");
        let mut changes = scene.changes();
        changes[1] = FileChange {
            path: scene.path("second.ly"),
            expected: Expectation::Revision(fingerprint(b"old second")),
            contents: b"new second".to_vec(),
        };
        let committed = commit_file_set(&changes, &[], &fingerprint, ".lf-").unwrap();
        let rollback = restore(
            &committed.entries,
            &committed.created_directories,
            ".lf-",
            Some(Fault::Restore(0)),
        );
        assert_eq!(
            rollback,
            Rollback::Incomplete {
                unrestored: vec![scene.path("main.ly")]
            }
        );
        assert_eq!(scene.read("second.ly").as_deref(), Some("old second"));
    }
}
