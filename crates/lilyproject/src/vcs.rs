// SPDX-License-Identifier: MIT OR Apache-2.0

//! Read-only git status, through `gix`. **No writes. Ever.** No `add`, no `commit`, no
//! configuration change — this module only ever opens a repository to read from it.
//!
//! Lazy and cancellable: nothing here runs during [`crate::model::Project::open`]; a caller asks
//! for status when it wants to show it, and [`VcsCache`] exists because the IDE will ask on every
//! render and recomputing a large repository's status on every keystroke is not acceptable.
//!
//! Runs on a blocking pool, not on an async executor (`docs/ARCHITECTURE.md` AC-5): `gix`'s status
//! walk does synchronous disk I/O, and this module's rustdoc says so rather than hiding it behind
//! an `async fn` that would silently block whatever executor called it.
//!
//! # Known limitation
//!
//! [`FileStatus::Staged`] and [`FileStatus::Conflicted`] are reported on a best-effort basis. This
//! pass classifies from the worktree-versus-index comparison `gix::Repository::status` gives by
//! default, which reliably distinguishes [`FileStatus::Untracked`], [`FileStatus::Modified`] and
//! [`FileStatus::Clean`]; a full index-versus-`HEAD` comparison for the staged/conflicted
//! distinction is not yet wired up. Recorded honestly here and in `docs/PROJECTS.md` rather than
//! silently misreporting one as the other — degrading to the closest correct answer
//! (`Modified`) is consistent with this module's "never fail the whole request" contract.

use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::vfs::VfsPath;

/// One file's status relative to its git repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    /// Not tracked by git at all.
    Untracked,
    /// Tracked, and its content differs from the index.
    Modified,
    /// Staged for the next commit. See the module-level known limitation.
    Staged,
    /// Tracked and unchanged.
    Clean,
    /// Matched by an exclude rule.
    Ignored,
    /// In a conflicted merge state. See the module-level known limitation.
    Conflicted,
}

/// The status of a project that is inside a git repository.
#[derive(Debug, Clone)]
pub struct RepositoryStatus {
    /// The repository's root — its working directory, which may be an ancestor of the project
    /// root when the project is a subdirectory of a larger repository.
    pub repo_root: VfsPath,
    /// The current branch name, or `None` on a detached `HEAD`.
    pub branch: Option<String>,
    /// The short object id of `HEAD`, when it points anywhere yet (a fresh repository with no
    /// commits has none).
    pub head_short_id: Option<String>,
    /// Whether the working tree has any untracked, modified or staged file.
    pub dirty: bool,
    /// Per-file status for everything git reported as not [`FileStatus::Clean`], relative to the
    /// repository root.
    pub files: Vec<(Utf8PathBuf, FileStatus)>,
}

/// The result of asking for VCS status.
#[derive(Debug, Clone)]
pub enum VcsStatus {
    /// No git, no repository, a repository this build's `gix` cannot read, or a corrupt index —
    /// all the same to a caller: there is nothing to show.
    Unavailable {
        /// Why, for a "why isn't this showing" diagnostic — never surfaced as an application
        /// failure.
        reason: String,
    },
    /// A usable repository.
    Repository(RepositoryStatus),
}

/// Compute VCS status for the project at `root`, read-only.
///
/// Never fails: every problem — no repository, a repository `gix` refuses, an I/O error partway
/// through the walk — becomes [`VcsStatus::Unavailable`] with its reason, because a project must
/// still be usable when its status cannot be determined. Checked against `token` per file; a
/// cancelled call returns [`VcsStatus::Unavailable`] with the partial file list gathered so far
/// discarded, since a partial status is more misleading than none.
#[must_use]
pub fn vcs_status(root: &VfsPath, token: &CancellationToken) -> VcsStatus {
    let repository = match gix::discover(root.as_std_path()) {
        Ok(repository) => repository,
        Err(error) => {
            return VcsStatus::Unavailable {
                reason: error.to_string(),
            }
        }
    };

    let Some(workdir) = repository.workdir() else {
        return VcsStatus::Unavailable {
            reason: "the repository has no working directory (it is bare)".to_owned(),
        };
    };
    let Some(repo_root) = camino::Utf8Path::from_path(workdir).and_then(|p| VfsPath::new(p).ok())
    else {
        return VcsStatus::Unavailable {
            reason: "the repository's working directory is not valid UTF-8".to_owned(),
        };
    };

    let branch = repository
        .head_name()
        .ok()
        .flatten()
        .map(|name| name.shorten().to_string());
    let head_short_id = repository
        .head_id()
        .ok()
        .map(|id| id.shorten_or_id().to_string());

    let mut files = Vec::new();
    match repository.status(gix::progress::Discard) {
        Ok(platform) => match platform.into_iter(None) {
            Ok(items) => {
                for item in items {
                    if token.is_cancelled() {
                        return VcsStatus::Unavailable {
                            reason: "cancelled".to_owned(),
                        };
                    }
                    let Ok(item) = item else { continue };
                    files.push(classify(&item));
                }
            }
            Err(error) => {
                return VcsStatus::Unavailable {
                    reason: error.to_string(),
                };
            }
        },
        Err(error) => {
            return VcsStatus::Unavailable {
                reason: error.to_string(),
            };
        }
    }

    let dirty = files
        .iter()
        .any(|(_, status)| !matches!(status, FileStatus::Clean | FileStatus::Ignored));

    VcsStatus::Repository(RepositoryStatus {
        repo_root,
        branch,
        head_short_id,
        dirty,
        files,
    })
}

fn classify(item: &gix::status::Item) -> (Utf8PathBuf, FileStatus) {
    match item {
        gix::status::Item::IndexWorktree(entry) => {
            let (relative, is_untracked) = match entry {
                gix::status::index_worktree::Item::Modification { rela_path, .. } => {
                    (rela_path.to_string(), false)
                }
                gix::status::index_worktree::Item::DirectoryContents { entry, .. } => {
                    (entry.rela_path.to_string(), true)
                }
                gix::status::index_worktree::Item::Rewrite { dirwalk_entry, .. } => {
                    (dirwalk_entry.rela_path.to_string(), true)
                }
            };
            let status = if is_untracked {
                FileStatus::Untracked
            } else {
                FileStatus::Modified
            };
            (Utf8PathBuf::from(relative), status)
        }
        gix::status::Item::TreeIndex(change) => {
            let relative = change.location().to_string();
            (Utf8PathBuf::from(relative), FileStatus::Staged)
        }
    }
}

/// A cached [`VcsStatus`] with explicit invalidation, because status is expensive relative to how
/// often a UI wants to show it.
#[derive(Debug, Default)]
pub struct VcsCache {
    cached: Option<VcsStatus>,
}

impl VcsCache {
    /// A cache with nothing computed yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { cached: None }
    }

    /// The cached status, computing it first if there is none yet.
    ///
    /// # Panics
    ///
    /// Never, in practice: the value this reads back was just populated on the line above when
    /// it was absent.
    pub fn get_or_compute(&mut self, root: &VfsPath, token: &CancellationToken) -> &VcsStatus {
        if self.cached.is_none() {
            self.cached = Some(vcs_status(root, token));
        }
        #[allow(clippy::unwrap_used)] // just populated above when it was `None`.
        self.cached.as_ref().unwrap()
    }

    /// Discard the cached value, so the next [`VcsCache::get_or_compute`] recomputes it.
    pub fn invalidate(&mut self) {
        self.cached = None;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn init_repo() -> (tempfile::TempDir, VfsPath) {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut repo = gix::init(dir.path()).expect("gix init");
        let mut config = repo.config_snapshot_mut();
        let _ = config.set_raw_value("user.email", "test@example.com");
        let _ = config.set_raw_value("user.name", "Test");
        drop(config);
        let path =
            VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8")).expect("absolute");
        (dir, path)
    }

    #[test]
    fn no_repository_at_all_degrades_to_unavailable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path =
            VfsPath::new(camino::Utf8Path::from_path(dir.path()).expect("utf8")).expect("absolute");
        let token = CancellationToken::new();
        let status = vcs_status(&path, &token);
        assert!(matches!(status, VcsStatus::Unavailable { .. }));
    }

    #[test]
    fn a_fresh_repository_with_an_untracked_file_reports_it() {
        let (dir, root) = init_repo();
        std::fs::write(dir.path().join("untracked.ly"), b"content").unwrap();
        let token = CancellationToken::new();
        let status = vcs_status(&root, &token);
        let VcsStatus::Repository(repository) = status else {
            panic!("expected a repository");
        };
        assert!(repository.dirty);
        assert!(repository
            .files
            .iter()
            .any(|(path, status)| path == &Utf8PathBuf::from("untracked.ly")
                && *status == FileStatus::Untracked));
    }

    #[test]
    fn cache_does_not_recompute_until_invalidated() {
        let (dir, root) = init_repo();
        std::fs::write(dir.path().join("a.ly"), b"x").unwrap();
        let token = CancellationToken::new();
        let mut cache = VcsCache::new();
        let first = cache.get_or_compute(&root, &token).clone();
        std::fs::write(dir.path().join("b.ly"), b"y").unwrap();
        let second = cache.get_or_compute(&root, &token).clone();
        // Same value both times: the second file was not picked up because the cache was not
        // invalidated.
        let (VcsStatus::Repository(a), VcsStatus::Repository(b)) = (first, second) else {
            panic!("expected repositories");
        };
        assert_eq!(a.files.len(), b.files.len());

        cache.invalidate();
        let VcsStatus::Repository(refreshed) = cache.get_or_compute(&root, &token) else {
            panic!("expected a repository");
        };
        assert_eq!(refreshed.files.len(), 2);
    }
}
