// SPDX-License-Identifier: MIT OR Apache-2.0

//! Which files a request may reach: the one place a path from a client becomes a path on disk.
//!
//! A client names files relative to the open project, or by absolute path. Either way the answer
//! is checked **after** symbolic links are resolved, so neither `..` nor a link inside the project
//! leads out of it.
//!
//! Three things outside the project stay reachable, because the editor needs them:
//!
//! - LilyPond sources the project includes, or links to, can be read and saved, since a shared library is
//!   edited like any other file; the others in its include directories can be read;
//! - LilyPond's own sources can be read, so that "go to definition" has somewhere to go;
//! - a file the **user** chose in a native dialog, which the application records through
//!   [`ShellState::approve_destination`]. A client has no way to approve a path itself.

use std::collections::HashSet;
use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{resolve_symlinks, VfsPath};

use crate::envelope::BridgeError;
use crate::handlers::{default_datadir, LiveProject, ShellState};

/// The files outside a project that are LilyPond input. Everything else out there stays closed
/// even when a score names it in an `\include`.
const SOURCE_EXTENSIONS: [&str; 4] = ["ly", "ily", "lyi", "scm"];

/// What a request wants to do with a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Access {
    Read,
    Save,
}

/// What may be reached for the open project, taken while its lock is held so that the checks,
/// which touch the disk, run without it.
#[derive(Debug)]
pub(crate) struct Reach {
    root: VfsPath,
    /// Directories whose sources may be read.
    readable: Vec<VfsPath>,
    /// Whether the project's index holds the requested path: a file an `\include` reached outside
    /// the project, or a link inside it.
    indexed: bool,
    approved: bool,
}

impl Reach {
    /// `path`, resolved against the project, and what may be done with it.
    pub(crate) fn of(
        state: &ShellState,
        live: &LiveProject,
        path: &str,
    ) -> Result<(VfsPath, Self), BridgeError> {
        let project = &live.project;
        let resolved = project
            .root()
            .join(path)
            .map_err(|error| BridgeError::invalid_request(format!("bad path {path:?}: {error}")))?;
        let reach = Self {
            root: project.root().clone(),
            readable: project.include_paths(),
            indexed: project.index().by_path(&resolved).is_some(),
            approved: state.is_approved_destination(&resolved),
        };
        Ok((resolved, reach))
    }

    /// Whether `path` may be used for `access`.
    ///
    /// **Blocks**: resolves symbolic links.
    pub(crate) fn check(&self, path: &VfsPath, access: Access) -> Result<(), BridgeError> {
        if self.approved || is_inside(path, &self.root) {
            return Ok(());
        }
        let source = physical(path).is_some_and(|path| is_source(&path));
        let allowed = source
            && (self.indexed
                || (access == Access::Read
                    && self
                        .readable
                        .iter()
                        .any(|directory| is_inside(path, directory))));
        if allowed {
            Ok(())
        } else {
            Err(outside(path))
        }
    }

    /// Whether `path` names something in the project itself: what creating, moving and deleting
    /// need. The project's own directory is not in it, and a link is judged by where the link is
    /// rather than by what it points at, since it is the link that moves.
    ///
    /// **Blocks**: resolves symbolic links.
    pub(crate) fn check_entry(&self, path: &VfsPath) -> Result<(), BridgeError> {
        let in_project = path
            .parent()
            .is_some_and(|parent| is_inside(&parent, &self.root))
            && path != &self.root;
        if in_project {
            Ok(())
        } else {
            Err(outside(path))
        }
    }
}

/// Resolve `path` for reading. LilyPond's data directory is looked up only for a path nothing else
/// allows, because finding it may start a toolchain scan.
pub(crate) async fn readable_path(
    state: &Arc<ShellState>,
    path: &str,
    token: CancellationToken,
) -> Result<VfsPath, BridgeError> {
    let (path, reach) = reach(state, path).await?;
    let (allowed, mut reach) = blocking(path.clone(), move |path| {
        (reach.check(path, Access::Read).is_ok(), reach)
    })
    .await?;
    if !allowed {
        reach.readable.extend(default_datadir(state, token).await);
        blocking(path.clone(), move |path| reach.check(path, Access::Read)).await??;
    }
    Ok(path)
}

/// Resolve `path` for creating, moving or deleting: in the project, nowhere else.
pub(crate) async fn project_entry(
    state: &Arc<ShellState>,
    path: &str,
) -> Result<VfsPath, BridgeError> {
    let (path, reach) = reach(state, path).await?;
    blocking(path.clone(), move |path| reach.check_entry(path)).await??;
    Ok(path)
}

/// Check a destination for a copy or an export: in the open project, or chosen by the user.
pub(crate) async fn writable_destination(
    state: &Arc<ShellState>,
    destination: &VfsPath,
) -> Result<(), BridgeError> {
    if state.is_approved_destination(destination) {
        return Ok(());
    }
    let root = {
        let cache = state.cache.lock().await;
        cache.live.as_ref().map(|live| live.project.root().clone())
    };
    let Some(root) = root else {
        return Err(outside(destination));
    };
    if blocking(destination.clone(), move |path| is_inside(path, &root)).await? {
        Ok(())
    } else {
        Err(outside(destination))
    }
}

async fn reach(state: &Arc<ShellState>, path: &str) -> Result<(VfsPath, Reach), BridgeError> {
    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return Err(BridgeError::invalid_request("no project is open"));
    };
    Reach::of(state, live, path)
}

async fn blocking<T: Send + 'static>(
    path: VfsPath,
    check: impl FnOnce(&VfsPath) -> T + Send + 'static,
) -> Result<T, BridgeError> {
    tokio::task::spawn_blocking(move || check(&path))
        .await
        .map_err(|error| BridgeError::internal(format!("path check panicked: {error}")))
}

fn outside(path: &VfsPath) -> BridgeError {
    BridgeError::invalid_request(format!(
        "{path} is outside this project; open it as a project, or use Save As to choose a place"
    ))
}

fn is_source(path: &VfsPath) -> bool {
    path.extension().is_some_and(|extension| {
        SOURCE_EXTENSIONS
            .iter()
            .any(|source| source.eq_ignore_ascii_case(extension))
    })
}

/// Whether `path` is `directory` or lies in it, once symbolic links are resolved.
///
/// **Blocks.**
pub(crate) fn is_inside(path: &VfsPath, directory: &VfsPath) -> bool {
    match (physical(path), physical(directory)) {
        (Some(path), Some(directory)) => path.starts_with(&directory),
        _ => false,
    }
}

/// `path` with its symbolic links resolved. The part that does not exist yet is kept as written;
/// `None` when a link on the way cannot be followed, since where it leads is then unknown.
fn physical(path: &VfsPath) -> Option<VfsPath> {
    let mut missing = Vec::new();
    let mut at = path.clone();
    loop {
        if let Ok(resolved) = resolve_symlinks(&at) {
            return missing
                .iter()
                .rev()
                .try_fold(resolved, |base, name: &String| base.join(name).ok());
        }
        // Present yet unresolvable: a dangling link, a loop, or a directory that may not be read.
        if std::fs::symlink_metadata(at.as_std_path()).is_ok() {
            return None;
        }
        missing.push(at.file_name()?.to_owned());
        at = at.parent()?;
    }
}

/// The destinations the user chose in a native dialog during this session.
#[derive(Debug, Default)]
pub(crate) struct ApprovedDestinations(std::sync::Mutex<HashSet<VfsPath>>);

impl ApprovedDestinations {
    pub(crate) fn insert(&self, path: VfsPath) {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(path);
    }

    pub(crate) fn contains(&self, path: &VfsPath) -> bool {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(path)
    }
}
