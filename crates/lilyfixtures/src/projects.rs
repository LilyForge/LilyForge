// SPDX-License-Identifier: MIT OR Apache-2.0

//! Project-tree fixtures: whole directory trees, not single files, for `lilyproject`'s tests.
//!
//! This module is deliberately parallel to [`crate::corpus`] rather than an extension of it:
//! [`crate::corpus::Fixture`] is one `.ly` file plus its declared includes, and a project fixture
//! is a directory — a manifest, several sources, sometimes a `.gitignore` — which does not fit
//! [`crate::corpus::FixtureMeta`]'s shape without distorting it.
//!
//! `lilyfixtures` stays at the `foundations` layer and knows nothing about `lilyproject`'s types:
//! a [`ProjectFixture`] exposes a directory and a file list, as data, and
//! [`materialise_project`] copies it into a temporary tree exactly as
//! [`crate::harness::materialise`] does for single-file fixtures. `lilyproject`'s own tests turn
//! that into a `Project` by calling `Project::open` on the result.

use camino::{Utf8Path, Utf8PathBuf};

use crate::corpus::Corpus;
use crate::error::{FixtureError, Result};
use crate::harness::TempTree;

/// The catalogue file under `fixtures/projects/`.
pub const PROJECTS_MANIFEST_FILE: &str = "manifest.toml";

/// One project-tree fixture: an id, what it exercises, and where its files are.
#[derive(Debug, Clone)]
pub struct ProjectFixture {
    /// Its identifier, and the name of its directory under `fixtures/projects/`.
    pub id: String,
    /// Which `lilyproject` behaviour it exercises, for `fixtures/README.md` and `--json` listings.
    pub description: String,
    /// Its root directory, absolute.
    pub root: Utf8PathBuf,
    /// Every file in the tree, relative to `root`, in a deterministic (sorted) order.
    pub files: Vec<Utf8PathBuf>,
}

/// Every project fixture declared in `fixtures/projects/manifest.toml`.
///
/// # Errors
///
/// [`FixtureError::NoCorpus`] if the corpus root cannot be found; [`FixtureError::ManifestUnreadable`]
/// or [`FixtureError::ManifestMalformed`] if the catalogue cannot be read or parsed.
pub fn all() -> Result<Vec<ProjectFixture>> {
    let root = projects_root()?;
    let manifest_path = root.join(PROJECTS_MANIFEST_FILE);
    let raw = std::fs::read_to_string(&manifest_path).map_err(|source| {
        FixtureError::ManifestUnreadable {
            path: manifest_path.clone(),
            source,
        }
    })?;
    let document: toml::Table =
        raw.parse()
            .map_err(|error: toml::de::Error| FixtureError::ManifestMalformed {
                path: manifest_path.clone(),
                reason: error.to_string(),
            })?;

    let entries = document
        .get("project")
        .and_then(toml::Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut fixtures = Vec::with_capacity(entries.len());
    for entry in entries {
        let id = entry
            .get("id")
            .and_then(toml::Value::as_str)
            .ok_or_else(|| FixtureError::ManifestMalformed {
                path: manifest_path.clone(),
                reason: "a [[project]] entry is missing `id`".to_owned(),
            })?
            .to_owned();
        let description = entry
            .get("description")
            .and_then(toml::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let fixture_root = root.join(&id);
        let files = list_files(&fixture_root)?;
        fixtures.push(ProjectFixture {
            id,
            description,
            root: fixture_root,
            files,
        });
    }

    Ok(fixtures)
}

/// The fixture named `id`, if the catalogue declares one.
///
/// # Errors
///
/// As [`all`].
pub fn get(id: &str) -> Result<Option<ProjectFixture>> {
    Ok(all()?.into_iter().find(|fixture| fixture.id == id))
}

/// Copy `fixture`'s whole tree into a fresh temporary directory.
///
/// **Blocks** on filesystem I/O (contract AC-5), like [`crate::harness::materialise`].
///
/// # Errors
///
/// [`FixtureError::Materialise`] if the temporary directory cannot be created or a file cannot be
/// copied.
pub fn materialise_project(fixture: &ProjectFixture) -> Result<TempTree> {
    let (directory, root) = crate::harness::new_temp_dir("lilyforge-project-fixture-")?;
    let written = crate::harness::copy_tree(&fixture.root, &root, &fixture.id)?;
    let entries = written
        .into_iter()
        .map(|path| (fixture.id.clone(), path))
        .collect();
    Ok(TempTree::from_parts(directory, root, entries))
}

fn projects_root() -> Result<Utf8PathBuf> {
    Ok(Corpus::default_root()?.join("projects"))
}

fn list_files(root: &Utf8Path) -> Result<Vec<Utf8PathBuf>> {
    let mut files = Vec::new();
    collect_files(root, root, &mut files)?;
    files.sort();
    Ok(files)
}

fn collect_files(root: &Utf8Path, dir: &Utf8Path, files: &mut Vec<Utf8PathBuf>) -> Result<()> {
    let entries =
        std::fs::read_dir(dir.as_std_path()).map_err(|source| FixtureError::Unreadable {
            id: dir.to_string(),
            path: dir.to_owned(),
            source,
        })?;
    for entry in entries {
        let entry = entry.map_err(|source| FixtureError::Materialise { source })?;
        let Ok(name) = Utf8PathBuf::from_path_buf(entry.file_name().into()) else {
            continue;
        };
        let child = dir.join(&name);
        if entry.path().is_dir() {
            collect_files(root, &child, files)?;
        } else if let Ok(relative) = child.strip_prefix(root) {
            files.push(relative.to_owned());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn the_catalogue_parses_and_every_fixture_has_files() {
        let fixtures = all().expect("catalogue reads");
        assert!(
            !fixtures.is_empty(),
            "at least one project fixture is expected"
        );
        for fixture in &fixtures {
            assert!(!fixture.files.is_empty(), "{} has no files", fixture.id);
        }
    }

    #[test]
    fn materialising_a_fixture_copies_every_file() {
        let fixtures = all().expect("catalogue reads");
        let fixture = fixtures.first().expect("at least one fixture");
        let tree = materialise_project(fixture).expect("materialises");
        for relative in &fixture.files {
            assert!(
                tree.root().join(relative).as_std_path().exists(),
                "{relative} was not copied"
            );
        }
    }

    #[test]
    fn get_finds_a_declared_fixture_and_none_for_an_unknown_one() {
        let fixtures = all().expect("catalogue reads");
        let first = fixtures.first().expect("at least one fixture");
        assert!(get(&first.id).expect("lookup").is_some());
        assert!(get("does-not-exist").expect("lookup").is_none());
    }
}
