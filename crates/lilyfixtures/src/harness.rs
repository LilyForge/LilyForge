// SPDX-License-Identifier: MIT OR Apache-2.0

//! Getting fixtures somewhere a test can use them.
//!
//! Two ways, because tests need two different things.
//!
//! **[`materialise`]** copies a selection into a fresh temporary directory, includes and all,
//! preserving the relative layout so that `\include "parts/common.ily"` resolves exactly as it does
//! in the corpus. For tests that run a real LilyPond, which needs real files.
//!
//! **[`memory_vfs`]** builds a [`Vfs`] over a [`MemoryFileSystem`] holding the same selection. For
//! everything else — which is most tests, and which `lilycore`'s own charter says should touch no
//! disk at all.
//!
//! # Why the corpus is never used in place
//!
//! A test that compiles a fixture where it lies writes `.pdf`, `.ps`, `.midi` and `.log` files into
//! `fixtures/`, and two tests doing it at once race on the same output names. So a temporary tree
//! is not a nicety: it is what makes `cargo test` reproducible and the working tree clean.
//!
//! Each [`TempTree`] gets a directory of its own from `tempfile`, which removes it on drop. Two
//! concurrent materialisations cannot collide, which `tests/corpus.rs` asserts by doing exactly
//! that from several threads.

use std::collections::BTreeSet;
use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use lilycore::text::Text;
use lilycore::vfs::{CaseSensitivity, MemoryFileSystem, Vfs, VfsPath};

use crate::corpus::Fixture;
use crate::error::{FixtureError, Result};

/// The absolute root a [`memory_vfs`] places fixtures under.
///
/// A path that cannot collide with anything real, so that a test which accidentally reaches the
/// operating system filesystem fails loudly rather than reading something it did not mean to.
pub const MEMORY_ROOT: &str = "/lilyforge-fixtures";

/// A temporary directory holding a materialised selection of fixtures.
///
/// Removed when this value is dropped. Hold it for as long as the paths are in use: binding it to
/// `_` drops it immediately and takes the files with it.
#[derive(Debug)]
pub struct TempTree {
    directory: tempfile::TempDir,
    root: Utf8PathBuf,
    entries: Vec<(String, Utf8PathBuf)>,
}

impl TempTree {
    /// The tree's root.
    #[must_use]
    pub fn root(&self) -> &Utf8Path {
        &self.root
    }

    /// Where the fixture with this identifier was written.
    #[must_use]
    pub fn path_of(&self, id: &str) -> Option<&Utf8Path> {
        self.entries
            .iter()
            .find(|(entry, _)| entry == id)
            .map(|(_, path)| path.as_path())
    }

    /// Every fixture in the tree, as `(id, path)` pairs in selection order.
    #[must_use]
    pub fn entries(&self) -> &[(String, Utf8PathBuf)] {
        &self.entries
    }

    /// Keep the directory rather than removing it on drop, and return where it is.
    ///
    /// For debugging a failing test: run it, keep the tree, and look at what LilyPond was actually
    /// given. Nothing in the crate calls this.
    #[must_use]
    pub fn keep(self) -> Utf8PathBuf {
        let root = self.root.clone();
        let _ = self.directory.keep();
        root
    }

    /// Build a value from its parts. `pub(crate)` so [`crate::projects::materialise_project`] can
    /// return the same type this module's own [`materialise`] does, without this module exposing
    /// a way to fabricate a [`TempTree`] that does not own a real temporary directory.
    pub(crate) fn from_parts(
        directory: tempfile::TempDir,
        root: Utf8PathBuf,
        entries: Vec<(String, Utf8PathBuf)>,
    ) -> Self {
        Self {
            directory,
            root,
            entries,
        }
    }
}

/// A fresh, empty temporary directory, prefixed for easy identification among a machine's other
/// temporary files.
pub(crate) fn new_temp_dir(prefix: &str) -> Result<(tempfile::TempDir, Utf8PathBuf)> {
    let directory = tempfile::Builder::new()
        .prefix(prefix)
        .tempdir()
        .map_err(|source| FixtureError::Materialise { source })?;
    let root = Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).map_err(|path| {
        FixtureError::Materialise {
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "the temporary directory {} is not valid UTF-8",
                    path.display()
                ),
            ),
        }
    })?;
    Ok((directory, root))
}

/// Copy a whole directory tree from `from` to `to`, recursively, byte for byte.
pub(crate) fn copy_tree(from: &Utf8Path, to: &Utf8Path, id: &str) -> Result<Vec<Utf8PathBuf>> {
    let mut written = Vec::new();
    std::fs::create_dir_all(to).map_err(|source| FixtureError::Materialise { source })?;
    for entry in
        std::fs::read_dir(from.as_std_path()).map_err(|source| FixtureError::Unreadable {
            id: id.to_owned(),
            path: from.to_owned(),
            source,
        })?
    {
        let entry = entry.map_err(|source| FixtureError::Materialise { source })?;
        let Ok(name) = Utf8PathBuf::from_path_buf(entry.file_name().into()) else {
            continue;
        };
        let from_child = from.join(&name);
        let to_child = to.join(&name);
        if entry.path().is_dir() {
            written.extend(copy_tree(&from_child, &to_child, id)?);
        } else {
            copy_into(&from_child, &to_child, id)?;
            written.push(to_child);
        }
    }
    Ok(written)
}

/// Copy `fixtures` and everything they `\include` into a fresh temporary tree.
///
/// The relative layout under the corpus root is preserved, so a fixture at
/// `includes/nested-include.ly` that includes `includes/parts/extra.ily` finds it at the same
/// relative position it does in the corpus, and its own `\include` resolves without a search path.
///
/// **Blocks** on filesystem I/O (contract AC-5).
///
/// # Errors
///
/// [`FixtureError::Materialise`] if the temporary directory cannot be created or a file cannot be
/// copied, and [`FixtureError::Unreadable`] if a fixture's own file is missing.
pub fn materialise(fixtures: &[&Fixture]) -> Result<TempTree> {
    let directory = tempfile::Builder::new()
        .prefix("lilyforge-fixtures-")
        .tempdir()
        .map_err(|source| FixtureError::Materialise { source })?;

    let root = Utf8PathBuf::from_path_buf(directory.path().to_path_buf()).map_err(|path| {
        FixtureError::Materialise {
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "the temporary directory {} is not valid UTF-8",
                    path.display()
                ),
            ),
        }
    })?;

    let mut entries = Vec::with_capacity(fixtures.len());
    // Two fixtures in one selection often share an include; copying it twice is harmless but
    // reading it twice is not free, and a set keeps the operation linear in distinct files.
    let mut copied: BTreeSet<Utf8PathBuf> = BTreeSet::new();

    for fixture in fixtures {
        let meta = fixture.metadata();
        let destination = root.join(&meta.path);
        copy_into(fixture.path(), &destination, meta.id.as_str())?;
        copied.insert(destination.clone());

        for (relative, absolute) in meta.includes.iter().zip(fixture.include_paths()) {
            let destination = root.join(relative);
            if copied.insert(destination.clone()) {
                copy_into(&absolute, &destination, meta.id.as_str())?;
            }
        }

        entries.push((meta.id.clone(), destination));
    }

    Ok(TempTree {
        directory,
        root,
        entries,
    })
}

fn copy_into(from: &Utf8Path, to: &Utf8Path, id: &str) -> Result<()> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|source| FixtureError::Materialise { source })?;
    }
    // A byte copy rather than a read-and-write: the `encoding` category holds files whose line
    // endings and byte-order mark are the point, and anything that decodes them would destroy them.
    std::fs::copy(from, to).map_err(|source| FixtureError::Unreadable {
        id: id.to_owned(),
        path: from.to_owned(),
        source,
    })?;
    Ok(())
}

/// Build a [`Vfs`] over memory holding `fixtures` and their includes.
///
/// Paths are `/lilyforge-fixtures/<relative path in the corpus>`, so a test can address a fixture
/// by the same relative path the manifest uses. See [`MEMORY_ROOT`].
///
/// **Blocks** while the fixtures are read from disk once; everything after that is in memory.
///
/// # Errors
///
/// [`FixtureError::Unreadable`] or [`FixtureError::NotUtf8`] if a fixture cannot be read, and
/// [`FixtureError::Core`] if a path cannot be formed.
///
/// # Examples
///
/// ```no_run
/// use lilyfixtures::{Corpus, FixtureFilter, Category, memory_vfs};
///
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let corpus = Corpus::load()?;
/// let minimal = corpus.select(&FixtureFilter::new().with_category(Category::Minimal));
/// let mut vfs = memory_vfs(&minimal)?;
///
/// // The whole selection is addressable without a single disk read from here on.
/// let path = lilycore::vfs::VfsPath::new("/lilyforge-fixtures/minimal/bare-note.ly")?;
/// let id = vfs.file_id(&path);
/// assert!(vfs.contents(id)?.to_string().contains("c"));
/// # Ok(())
/// # }
/// ```
pub fn memory_vfs(fixtures: &[&Fixture]) -> Result<Vfs> {
    let filesystem = Arc::new(MemoryFileSystem::new());
    let root = VfsPath::new(MEMORY_ROOT)?;

    for fixture in fixtures {
        let meta = fixture.metadata();
        filesystem.insert(root.join(&meta.path)?, fixture.bytes()?);

        for (relative, absolute) in meta.includes.iter().zip(fixture.include_paths()) {
            let bytes = std::fs::read(&absolute).map_err(|source| FixtureError::Unreadable {
                id: meta.id.clone(),
                path: absolute.clone(),
                source,
            })?;
            filesystem.insert(root.join(relative)?, bytes);
        }
    }

    Ok(Vfs::new(filesystem, CaseSensitivity::Sensitive))
}

/// The same as [`memory_vfs`], and also the [`Text`] of each fixture, keyed by identifier.
///
/// For a test that wants the content rather than the paths — which is most of `lilyparse`'s.
///
/// # Errors
///
/// As [`memory_vfs`], plus [`FixtureError::Core`] if a fixture is larger than
/// [`TextSize`](lilycore::span::TextSize) can address.
pub fn memory_texts(fixtures: &[&Fixture]) -> Result<Vec<(String, Text)>> {
    fixtures
        .iter()
        .map(|fixture| {
            let text = Text::from_str(&fixture.text()?)?;
            Ok((fixture.id().to_owned(), text))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    // `docs/CONVENTIONS.md` §1.4 permits panicking constructs in test code; the allowance is an
    // inner attribute on the `#[cfg(test)]` module and nowhere wider.
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn materialising_nothing_yields_an_empty_tree_rather_than_a_failure() {
        let tree = materialise(&[]).unwrap();
        assert!(tree.entries().is_empty());
        assert!(tree.root().is_dir());
    }

    #[test]
    fn an_empty_memory_vfs_is_usable() {
        let vfs = memory_vfs(&[]).unwrap();
        assert!(vfs.is_empty());
    }

    #[test]
    fn a_temporary_tree_is_removed_when_it_is_dropped() {
        let root = {
            let tree = materialise(&[]).unwrap();
            tree.root().to_owned()
        };
        assert!(!root.exists(), "{root} outlived its TempTree");
    }
}
