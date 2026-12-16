// SPDX-License-Identifier: MIT OR Apache-2.0

//! Wiring [`AnalysisHost`](lilyparse::db::AnalysisHost) to a real, resolved
//! [`Workspace`](lilyproject::model::Workspace) — the seam `lilyparse`'s query database leaves open
//! on purpose, since resolving an include needs a project and `lilyparse` has none.
//!
//! `AnalysisHost::set_include_resolution(file, site, target)` takes `site` as a plain `usize`: the
//! index of an `\include` directive within that file's own directive list, in source order. This
//! module's whole job is producing that index correctly and feeding it the right `target`, for
//! every file `lilyproject` has content-scanned — nothing here re-resolves an include path itself;
//! `lilyproject::include::IncludeGraph` already did that, with LilyPond's measured search order.

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{FileEvent, FileEventKind, Vfs};
use lilyparse::db::AnalysisHost;
use lilyproject::model::ProjectFileId;
use lilyproject::model::{OpenOptions, Project};

use crate::server::LanguageServer;

/// Opens `root` as a content-scanned project — walking its resolved `IncludeGraph` and calling
/// `set_include_resolution` once per site — and immediately synchronises every include site it
/// finds.
pub(crate) fn open_project_root(server: &mut LanguageServer, root: &lilycore::vfs::VfsPath) {
    let token = CancellationToken::new();
    let opts = OpenOptions {
        scan_content: true,
        ..OpenOptions::default()
    };
    match server
        .workspace
        .add_project_with_options(root, &opts, &token)
    {
        Ok((_project, diagnostics)) => {
            if !diagnostics.is_empty() {
                tracing::debug!(
                    count = diagnostics.len(),
                    root = %root.as_str(),
                    "diagnostics while opening workspace root",
                );
            }
            sync_last_project(server);
        }
        Err(error) => {
            tracing::warn!(%error, root = %root.as_str(), "failed to open workspace root as a project");
        }
    }
}

/// A file opened with no enclosing project (no `lilyforge.toml`, no workspace root covering it)
/// still gets diagnostics. This opens its parent directory as a manifest-less project —
/// `lilyproject`'s own manifest-less synthesis applies exactly as it does for the CLI — so its
/// `\include`s still resolve.
///
/// # The filesystem root is never a project
///
/// `Project::open` scans its root's whole subtree to build the index, so adopting `/` (or a drive
/// root on Windows) as a manifest-less project means walking every file on the machine, inside a
/// blocking `did_open`. Found by `apps/lilyls-server/tests/conformance.rs`, which opened
/// `file:///name.ly` and left the server in `opendir` for twelve minutes before it was killed. A
/// file directly at the root gets no project, exactly as a path with no parent already does; it is
/// still analysed on its own, since `compilation_root_for` falls back to the file itself.
pub(crate) fn ensure_project_for(server: &mut LanguageServer, path: &lilycore::vfs::VfsPath) {
    if server.workspace.project_containing(path).is_some() {
        return;
    }
    let Some(root) = path.parent() else {
        return;
    };
    if root.is_root() {
        return;
    }
    open_project_root(server, &root);
}

/// After an edit, re-scan the file's project (via a synthetic VFS event through
/// `ProjectIndex::apply`, which re-reads `Vfs::contents` — the overlay, if the file has one) and
/// re-issue `set_include_resolution` for whatever the resulting `IndexDelta` says changed.
pub(crate) fn on_document_changed(server: &mut LanguageServer, path: &lilycore::vfs::VfsPath) {
    let Some(index) = project_index_containing(server, path) else {
        return;
    };
    let token = CancellationToken::new();
    let events = [FileEvent {
        path: path.clone(),
        kind: FileEventKind::Modified,
    }];

    let Some((project, vfs)) = server.workspace.project_and_vfs_mut(index) else {
        return;
    };
    let delta = match project.index_mut().apply(vfs, &events, &token) {
        Ok(delta) => delta,
        Err(error) => {
            tracing::warn!(%error, "ProjectIndex::apply failed");
            return;
        }
    };
    project.refresh_entry_points();

    for file in delta
        .added
        .iter()
        .chain(delta.changed.iter())
        .copied()
        .collect::<Vec<_>>()
    {
        resolve_includes_for_file(project, vfs, &mut server.host, file);
    }
}

fn project_index_containing(
    server: &LanguageServer,
    path: &lilycore::vfs::VfsPath,
) -> Option<usize> {
    server
        .workspace
        .projects()
        .iter()
        .enumerate()
        .filter(|(_, project)| path.starts_with(project.root()) || path == project.root())
        .max_by_key(|(_, project)| project.root().as_str().len())
        .map(|(index, _)| index)
}

fn sync_last_project(server: &mut LanguageServer) {
    if server.workspace.projects().is_empty() {
        return;
    }
    let index = server.workspace.projects().len() - 1;
    let Some((project, vfs)) = server.workspace.project_and_vfs_mut(index) else {
        return;
    };
    let ids: Vec<ProjectFileId> = project.index().files().map(|file| file.id).collect();
    for id in ids {
        resolve_includes_for_file(project, vfs, &mut server.host, id);
    }
}

/// The core of the wiring: for one project file, walk its own scanned `\include` sites in order
/// (their position in that list *is* the `site: usize` `AnalysisHost::set_include_resolution`
/// expects, since `lilyproject::include::CstScanner` builds it one-for-one from the same
/// `lilyparse::directives::scan_directives` call `AnalysisHost` itself uses internally) and record
/// each one's resolution — `Some(file_id)` for a site `IncludeGraph::includes_of` resolved, `None`
/// for one that is unresolved or points outside the VFS (a system include).
fn resolve_includes_for_file(
    project: &Project,
    vfs: &mut Vfs,
    host: &mut AnalysisHost,
    file: ProjectFileId,
) {
    let index = project.index();
    let Some(project_file) = index.by_id(file) else {
        return;
    };
    let Some(scan) = project_file.scan.as_ref() else {
        return;
    };
    let Some(file_id) = index.vfs_file_id(file, vfs) else {
        return;
    };

    // `AnalysisHost` only knows a file's text once told, via `set_file_text` — never by reading
    // the filesystem itself (`db::host`'s own documented rule, quoted in this module's doc
    // comment). A file `\include`d by an open document but never itself opened as a tab would
    // otherwise be entirely invisible to the query engine, and `compilation_unit_closure`/
    // `Snapshot::index` would come back `None` the moment they tried to reach it.
    // `Vfs::contents` returns the overlay when one exists, so this never regresses a file that
    // `did_open`/`did_change` already gave `AnalysisHost` a newer text for.
    if let Ok(text) = vfs.contents(file_id) {
        host.set_file_text(file_id, text);
    }

    let resolved = index.include_graph().includes_of(file).to_vec();

    for (site, include_site) in scan.includes.iter().enumerate() {
        let target = resolved
            .iter()
            .find(|edge| {
                edge.site.spelling == include_site.spelling && edge.site.span == include_site.span
            })
            .and_then(|edge| index.vfs_file_id(edge.to, vfs));
        host.set_include_resolution(file_id, site, target);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use lilycore::vfs::{Vfs, VfsPath};

    use super::*;
    use crate::server::ServerConfig;
    use crate::test_support;

    /// A file directly at the filesystem root must not make the server adopt the root as a
    /// project. `Project::open` scans its root's whole subtree, so adopting `/` means walking every
    /// file on the machine inside a blocking `did_open` — see [`ensure_project_for`]'s own doc for
    /// the twelve-minute `opendir` that found this.
    #[test]
    fn a_document_at_the_filesystem_root_adopts_no_project() {
        let (vfs, fs) = Vfs::in_memory();
        let root_file = VfsPath::new("/score.ly").unwrap();
        fs.insert_str(root_file.clone(), "\\version \"2.24.0\"\n{ c4 }\n");
        let mut server = LanguageServer::new(vfs, ServerConfig::default());

        ensure_project_for(&mut server, &root_file);
        assert!(
            server.workspace.projects().is_empty(),
            "the filesystem root is never a project"
        );
    }

    /// The ordinary case still opens the parent, so a standalone buffer in a real directory keeps
    /// the manifest-less project its `\include`s resolve through.
    #[test]
    fn a_document_in_a_directory_still_adopts_its_parent() {
        let (vfs, fs) = Vfs::in_memory();
        let file = VfsPath::new("/pieces/score.ly").unwrap();
        fs.insert_str(file.clone(), "\\version \"2.24.0\"\n{ c4 }\n");
        let mut server = LanguageServer::new(vfs, ServerConfig::default());

        ensure_project_for(&mut server, &file);
        assert_eq!(server.workspace.projects().len(), 1);
    }

    /// The index matches an `\include` by where it stands, so an edit above one must move what the
    /// include graph recorded, or every definition it reaches goes missing.
    #[test]
    fn an_edit_that_moves_an_include_keeps_it_resolved() {
        let (vfs, fs) = Vfs::in_memory();
        let source = "\\version \"2.26.0\"\n\\include \"notes.ily\"\n{ \\melody }\n";
        fs.insert_str(VfsPath::new("/piece/score.ly").unwrap(), source);
        fs.insert_str(
            VfsPath::new("/piece/notes.ily").unwrap(),
            "melody = { c4 }\n",
        );
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        let uri = "file:///piece/score.ly";
        server
            .initialize(test_support::fake_initialize_params_with_root(
                "file:///piece",
                &[],
            ))
            .unwrap();
        server.initialized();
        server.did_open(test_support::fake_did_open(uri, source));

        let token = CancellationToken::new();
        let uri_value = uri.parse().unwrap();
        assert_eq!(server.diagnostics(&uri_value, &token).unwrap(), []);

        // Twice: the second edit must find what the first one recorded.
        for (version, prefix) in [(2, "% one\n"), (3, "% one\n% two\n")] {
            server.did_change(test_support::fake_did_change_whole(
                uri,
                version,
                &format!("{prefix}{source}"),
            ));
            assert_eq!(server.diagnostics(&uri_value, &token).unwrap(), []);
        }
    }

    /// A library outside the project is not indexed until something includes it, so the edit that
    /// adds the `\include` has to read it, and whatever it includes in turn.
    #[test]
    fn an_edit_that_includes_a_new_library_reads_it() {
        let (vfs, fs) = Vfs::in_memory();
        let source = "\\version \"2.26.0\"\n{ c4 }\n";
        for (path, content) in [
            ("/piece/score.ly", source),
            (
                "/lib/notes.ily",
                "\\include \"more.ily\"\nmelody = { c4 }\n",
            ),
            ("/lib/more.ily", "tune = { d4 }\n"),
        ] {
            fs.insert_str(VfsPath::new(path).unwrap(), content);
        }
        let mut server = LanguageServer::new(vfs, ServerConfig::default());
        let uri = "file:///piece/score.ly";
        server
            .initialize(test_support::fake_initialize_params_with_root(
                "file:///piece",
                &[],
            ))
            .unwrap();
        server.initialized();
        server.did_open(test_support::fake_did_open(uri, source));

        server.did_change(test_support::fake_did_change_whole(
            uri,
            2,
            "\\version \"2.26.0\"\n\\include \"/lib/notes.ily\"\n{ \\melody \\tune }\n",
        ));

        let token = CancellationToken::new();
        let uri = uri.parse().unwrap();
        assert_eq!(server.diagnostics(&uri, &token).unwrap(), []);
    }
}
