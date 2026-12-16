// SPDX-License-Identifier: MIT OR Apache-2.0

//! Writing a generated project: all of it, or none of it.
//!
//! A project is written into a **staging directory** beside the destination — named with
//! [`crate::ATOMIC_WRITE_TMP_PREFIX`], so a workspace index watching the parent ignores it — and
//! then renamed into place in one step. A failure while staging removes the staging directory; a
//! destination that already holds anything is refused before a byte is written and again at the
//! rename, which the operating system itself refuses over a non-empty directory. The destination
//! therefore either does not exist (or is the empty directory it was), or holds the complete
//! project: never half of one.
//!
//! What is not protected against is a stop of the process *during staging*: the staging directory
//! is then left behind, hidden and named so its origin is obvious, and the destination is
//! untouched.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use lilycore::vfs::VfsPath;

use super::generate::GeneratedProject;

/// Why a generated project could not be created.
#[derive(Debug, thiserror::Error)]
pub enum CreateError {
    /// The destination's parent directory does not exist.
    #[error("{path} does not exist; choose an existing folder to create the project in")]
    ParentMissing {
        /// The missing parent.
        path: String,
    },
    /// The destination exists and is a file.
    #[error("{path} is a file, not a folder")]
    NotADirectory {
        /// The destination.
        path: String,
    },
    /// The destination exists and holds something.
    #[error("{path} already exists and is not empty; nothing was written")]
    NotEmpty {
        /// The destination.
        path: String,
    },
    /// The destination names no directory (`/`, `..`).
    #[error("`{path}` is not a folder a project can be created as")]
    InvalidDestination {
        /// The destination as given.
        path: String,
    },
    /// A generated path would leave the project.
    #[error("the generated path `{path}` is not inside the project")]
    UnsafePath {
        /// The generated path.
        path: String,
    },
    /// The filesystem refused; nothing is left at the destination.
    #[error("could not {operation} {path}: {source}; nothing was written to the destination")]
    Io {
        /// What was being done.
        operation: &'static str,
        /// The path involved.
        path: String,
        /// The operating system's error.
        #[source]
        source: std::io::Error,
    },
}

impl CreateError {
    /// A stable code for the bridge and the CLI's `--json`.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        match self {
            Self::ParentMissing { .. } => "project.create.parent-missing",
            Self::NotADirectory { .. } => "project.create.not-a-directory",
            Self::NotEmpty { .. } => "project.create.not-empty",
            Self::InvalidDestination { .. } => "project.create.invalid-destination",
            Self::UnsafePath { .. } => "project.create.unsafe-path",
            Self::Io { .. } => "project.create.io",
        }
    }
}

/// Whether a project could be created at `into` right now, without writing anything.
///
/// # Errors
///
/// The [`CreateError`] [`create_project`] would return before staging.
pub fn check_destination(into: &VfsPath) -> Result<(), CreateError> {
    destination(into.as_std_path()).map(|_| ())
}

/// Whether the destination existed as an empty directory.
fn destination(into: &Path) -> Result<bool, CreateError> {
    let display = || into.display().to_string();
    let Some(parent) = into.parent().filter(|_| {
        into.file_name()
            .is_some_and(|name| name != "." && name != "..")
    }) else {
        return Err(CreateError::InvalidDestination { path: display() });
    };
    if !parent.is_dir() {
        return Err(CreateError::ParentMissing {
            path: parent.display().to_string(),
        });
    }
    match std::fs::symlink_metadata(into) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(CreateError::Io {
            operation: "inspect",
            path: display(),
            source,
        }),
        Ok(metadata) if !metadata.is_dir() => Err(CreateError::NotADirectory { path: display() }),
        Ok(_) => {
            let mut entries = std::fs::read_dir(into).map_err(|source| CreateError::Io {
                operation: "list",
                path: display(),
                source,
            })?;
            if entries.next().is_some() {
                Err(CreateError::NotEmpty { path: display() })
            } else {
                Ok(true)
            }
        }
    }
}

static STAGING_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(test)]
thread_local! {
    /// Test-only: fail staging after this many files have been written.
    pub(crate) static FAIL_STAGING_AFTER: std::cell::Cell<Option<usize>> =
        const { std::cell::Cell::new(None) };
    /// Test-only: run between staging and the rename into place.
    pub(crate) static BEFORE_RENAME: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Write `project` as the new directory `into`, returning every file written.
///
/// # Errors
///
/// [`CreateError`]; in every case the destination holds nothing this call wrote.
pub fn create_project(
    project: &GeneratedProject,
    into: &VfsPath,
) -> Result<Vec<VfsPath>, CreateError> {
    let target = into.as_std_path();
    for file in &project.files {
        if !is_safe_relative(&file.path) {
            return Err(CreateError::UnsafePath {
                path: file.path.clone(),
            });
        }
    }
    let existed_empty = destination(target)?;
    let parent = target.parent().unwrap_or(target);
    let name = target
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staging = parent.join(format!(
        "{}project-{name}-{}-{}",
        crate::ATOMIC_WRITE_TMP_PREFIX,
        std::process::id(),
        STAGING_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));

    if let Err(error) = stage(project, &staging) {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(error);
    }

    #[cfg(test)]
    if let Some(hook) = BEFORE_RENAME.with(|hook| hook.borrow_mut().take()) {
        hook();
    }

    if existed_empty {
        if let Err(source) = std::fs::remove_dir(target) {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(match destination(target) {
                Err(error) => error,
                Ok(_) => CreateError::Io {
                    operation: "replace",
                    path: target.display().to_string(),
                    source,
                },
            });
        }
    }
    if let Err(source) = rename_new_directory(&staging, target) {
        let _ = std::fs::remove_dir_all(&staging);
        if existed_empty && !target.exists() {
            let _ = std::fs::create_dir(target);
        }
        return Err(match destination(target) {
            Err(error @ (CreateError::NotEmpty { .. } | CreateError::NotADirectory { .. })) => {
                error
            }
            _ => CreateError::Io {
                operation: "move the finished project to",
                path: target.display().to_string(),
                source,
            },
        });
    }

    project
        .files
        .iter()
        .map(|file| {
            into.join(camino::Utf8PathBuf::from(&file.path))
                .map_err(|_| CreateError::UnsafePath {
                    path: file.path.clone(),
                })
        })
        .collect()
}

/// Rename `from` to `to`, refusing to replace anything that has appeared at `to`.
fn rename_new_directory(from: &Path, to: &Path) -> std::io::Result<()> {
    if std::fs::symlink_metadata(to).is_ok() {
        // Something appeared since the destination was checked. `rename` would replace an empty
        // directory on Unix; refuse instead, and let the caller report what is there.
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "the destination appeared while the project was being written",
        ));
    }
    std::fs::rename(from, to)
}

fn stage(project: &GeneratedProject, staging: &Path) -> Result<(), CreateError> {
    std::fs::create_dir(staging).map_err(|source| io("create", staging, source))?;
    for (position, file) in project.files.iter().enumerate() {
        #[cfg(test)]
        if FAIL_STAGING_AFTER.with(std::cell::Cell::get) == Some(position) {
            return Err(io(
                "write",
                staging,
                std::io::Error::other("injected staging failure"),
            ));
        }
        let _ = position;
        let path: PathBuf = file
            .path
            .split('/')
            .fold(staging.to_path_buf(), |path, segment| path.join(segment));
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| io("create", parent, source))?;
        }
        let mut handle =
            std::fs::File::create(&path).map_err(|source| io("create", &path, source))?;
        handle
            .write_all(file.contents.as_bytes())
            .map_err(|source| io("write", &path, source))?;
        handle
            .sync_all()
            .map_err(|source| io("flush", &path, source))?;
    }
    Ok(())
}

fn io(operation: &'static str, path: &Path, source: std::io::Error) -> CreateError {
    CreateError::Io {
        operation,
        path: path.display().to_string(),
        source,
    }
}

fn is_safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|segment| !segment.is_empty() && segment != "." && segment != "..")
}
