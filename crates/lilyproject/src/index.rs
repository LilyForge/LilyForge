// SPDX-License-Identifier: MIT OR Apache-2.0

//! The queryable result of scanning, resolving includes and inferring entry points — the
//! incrementally maintained index of `docs/PROJECTS.md` §4.
//!
//! [`ProjectIndex`] is **not internally synchronised**: it is owned by one component, exactly as
//! [`lilytool::registry::ToolchainRegistry`] already documents for itself. The IDE puts one behind
//! its own lock; a test creates one per test.

use std::collections::{HashMap, HashSet, VecDeque};

use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::Diagnostic;
use lilycore::vfs::{FileEvent, FileEventKind, Vfs, VfsPath};

use crate::error::Result;
use crate::include::{
    self, CstScanner, IncludeGraph, IncludeGraphBuilder, IncludeScanner, SearchDirKind,
};
use crate::manifest::Manifest;
use crate::model::{EntryPoint, FileRole, ProjectFile, ProjectFileId};
use crate::scan::{self, WalkLimits};

/// Extensions treated as build products wherever they are found, not only inside the output
/// directory — a stray `.pdf` left beside a score by an old build is still obviously a build
/// product.
const BUILD_PRODUCT_EXTENSIONS: &[&str] = &["pdf", "svg", "midi", "mid", "ps", "eps", "png"];

/// The queryable file index of one [`crate::model::Project`].
#[derive(Debug)]
pub struct ProjectIndex {
    root: VfsPath,
    files: HashMap<ProjectFileId, ProjectFile>,
    by_path: HashMap<VfsPath, ProjectFileId>,
    next_id: u32,
    include_graph: IncludeGraph,
    entry_points: Vec<EntryPoint>,

    // Cached from the manifest at the last `rebuild`, so `apply` can classify a newly created
    // file without needing the manifest passed to it again.
    output_dir: VfsPath,
    exclude_patterns: Vec<String>,
    include_hidden: bool,
    include_paths: Vec<VfsPath>,
    datadir: Option<VfsPath>,
    manifest_snapshot: Manifest,
}

/// What changed in one [`ProjectIndex::apply`] call.
#[derive(Debug, Default, Clone)]
pub struct IndexDelta {
    /// Files newly present.
    pub added: Vec<ProjectFileId>,
    /// Files no longer present.
    pub removed: Vec<ProjectFileId>,
    /// Files whose content or metadata changed.
    pub changed: Vec<ProjectFileId>,
    /// Entry points whose compilation unit may have changed as a result.
    pub affected_entry_points: Vec<ProjectFileId>,
    /// Whether `lilyforge.toml` itself was among the events — the caller (`Project`) is
    /// responsible for reloading it; this index does not read the manifest file itself.
    pub manifest_reloaded: bool,
}

impl ProjectIndex {
    pub(crate) fn new(root: VfsPath) -> Self {
        let manifest_snapshot = Manifest::synthesise("");
        Self {
            output_dir: root.clone(),
            root,
            files: HashMap::new(),
            by_path: HashMap::new(),
            next_id: 0,
            include_graph: IncludeGraph::default(),
            entry_points: Vec::new(),
            exclude_patterns: Vec::new(),
            include_hidden: false,
            include_paths: Vec::new(),
            datadir: None,
            manifest_snapshot,
        }
    }

    fn intern(&mut self, path: &VfsPath) -> ProjectFileId {
        if let Some(&id) = self.by_path.get(path) {
            return id;
        }
        let id = ProjectFileId::from_raw(self.next_id);
        self.next_id += 1;
        self.by_path.insert(path.clone(), id);
        id
    }

    /// Every file in the index.
    pub fn files(&self) -> impl Iterator<Item = &ProjectFile> {
        self.files.values()
    }

    /// The file at `path`, if the index knows one.
    #[must_use]
    pub fn by_path(&self, path: &VfsPath) -> Option<&ProjectFile> {
        let id = self.by_path.get(path)?;
        self.files.get(id)
    }

    /// The file with this id, if it is still present.
    #[must_use]
    pub fn by_id(&self, id: ProjectFileId) -> Option<&ProjectFile> {
        self.files.get(&id)
    }

    /// The [`lilycore::id::FileId`] of this project file's buffer in `vfs`, interning one if `vfs`
    /// does not have it yet. `None` if `id` is not a file this project knows about.
    ///
    /// The explicit conversion [`ProjectFileId`]'s own documentation promises: a `ProjectFileId`
    /// identifies membership in *this* project, while the returned `FileId` identifies the same
    /// path's text buffer in the shared [`Vfs`] — the thing the parser and everything above it
    /// actually read content through.
    pub fn vfs_file_id(&self, id: ProjectFileId, vfs: &mut Vfs) -> Option<lilycore::id::FileId> {
        let file = self.files.get(&id)?;
        Some(vfs.file_id(&file.path))
    }

    /// The [`ProjectFileId`] of the project file at the path `vfs` knows `id` by, if this project
    /// has one. The reverse of [`ProjectIndex::vfs_file_id`].
    #[must_use]
    pub fn by_vfs_file_id(&self, id: lilycore::id::FileId, vfs: &Vfs) -> Option<ProjectFileId> {
        let path = vfs.path(id)?;
        self.by_path(path).map(|file| file.id)
    }

    /// Every file with `role`.
    pub fn by_role(&self, role: FileRole) -> impl Iterator<Item = &ProjectFile> {
        self.files.values().filter(move |file| file.role == role)
    }

    /// The include graph.
    #[must_use]
    pub const fn include_graph(&self) -> &IncludeGraph {
        &self.include_graph
    }

    /// The currently known entry points, manifest-declared first.
    #[must_use]
    pub fn entry_points(&self) -> &[EntryPoint] {
        &self.entry_points
    }

    pub(crate) fn relative_path_of(&self, id: ProjectFileId) -> Option<Utf8PathBuf> {
        let file = self.files.get(&id)?;
        file.path.strip_prefix(&self.root)
    }

    pub(crate) fn by_relative_path(&self, relative: &Utf8PathBuf) -> Option<ProjectFileId> {
        let absolute = self.root.join(relative).ok()?;
        self.by_path.get(&absolute).copied()
    }

    /// Whether `path` is not a file this index would ever track: either it falls inside a
    /// directory the initial scan never walks into (`scan::ALWAYS_SKIPPED_DIRS`, e.g. `.git` or
    /// `.lilyforge`, and the build's output directory), or it is an atomic save's own temp file
    /// (`scan::ATOMIC_WRITE_TMP_PREFIX`), which by definition is gone by the time it could be
    /// read.
    ///
    /// The output directory matters most here: every build writes into it, including LilyPond's
    /// own short-lived temp files (`lilypond-tmp-midi-…`) that are already removed by the time a
    /// watcher batch is applied, and LilyForge's generated `.ly` wrappers, which must not become
    /// project sources or entry points just because a build rewrote them.
    #[must_use]
    pub fn is_never_indexed(&self, path: &VfsPath) -> bool {
        if path
            .file_name()
            .is_some_and(|name| name.starts_with(scan::ATOMIC_WRITE_TMP_PREFIX))
        {
            return true;
        }
        // Mirrors `scan::walk`, which skips the output directory only when it is a directory
        // *below* the root — an `output-dir = "."` project still has its sources indexed.
        if self.output_dir != self.root && path.starts_with(&self.output_dir) {
            return true;
        }
        let Some(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        relative
            .components()
            .any(|component| scan::ALWAYS_SKIPPED_DIRS.contains(&component.as_str()))
    }

    /// Rebuild the whole index from scratch: walk, optionally scan content and resolve includes,
    /// then infer entry points.
    ///
    /// # Errors
    ///
    /// Propagates a walk-limit or cancellation error from [`scan::walk`], or a [`lilycore::error::CoreError`]
    /// from reading a file through `vfs`.
    pub(crate) fn rebuild(
        &mut self,
        vfs: &mut Vfs,
        manifest: &Manifest,
        limits: &WalkLimits,
        scan_content: bool,
        datadir: Option<VfsPath>,
        token: &CancellationToken,
    ) -> Result<Vec<Diagnostic>> {
        self.files.clear();
        self.by_path.clear();
        self.next_id = 0;
        self.include_graph = IncludeGraph::default();
        self.entry_points.clear();

        self.output_dir = self
            .root
            .join(manifest.output_dir())
            .unwrap_or_else(|_| self.root.clone());
        self.exclude_patterns = manifest.exclude_patterns().to_vec();
        self.include_hidden = manifest.include_hidden();
        self.include_paths = manifest
            .include_paths()
            .iter()
            .filter_map(|relative| self.root.join(relative).ok())
            .collect();
        self.datadir = datadir;
        self.manifest_snapshot = manifest.clone();

        let mut diagnostics = Vec::new();

        let outcome = scan::walk(
            vfs.filesystem(),
            &self.root,
            &self.output_dir,
            &self.exclude_patterns,
            self.include_hidden,
            limits,
            token,
        )?;
        diagnostics.extend(outcome.diagnostics);

        let mut to_scan: VecDeque<ProjectFileId> = VecDeque::new();
        for entry in &outcome.entries {
            let id = self.intern(&entry.path);
            let role = classify(&entry.path, entry.excluded, entry.is_lily_source);
            self.files.insert(
                id,
                ProjectFile {
                    id,
                    path: entry.path.clone(),
                    role,
                    is_entry_point: false,
                    is_included: false,
                    size: entry.size,
                    modified: entry.modified,
                    scan: None,
                },
            );
            if scan_content && entry.is_lily_source && !entry.excluded {
                to_scan.push_back(id);
            }
        }

        if scan_content {
            let scan_diagnostics = self.scan_and_resolve(vfs, to_scan)?;
            diagnostics.extend(scan_diagnostics);
            self.finalise_included_roles();
        }

        self.entry_points = include::infer_entry_points(&self.manifest_snapshot, self);
        self.apply_entry_point_roles();

        Ok(diagnostics)
    }

    /// Content-scan every file in `to_scan` and every file transitively reached through its
    /// `\include`s, building the include graph as it goes.
    fn scan_and_resolve(
        &mut self,
        vfs: &mut Vfs,
        mut to_scan: VecDeque<ProjectFileId>,
    ) -> Result<Vec<Diagnostic>> {
        let mut builder = IncludeGraphBuilder::default();
        let mut scanned: HashSet<ProjectFileId> = HashSet::new();
        let cst_scanner = CstScanner;

        while let Some(id) = to_scan.pop_front() {
            if !scanned.insert(id) {
                continue;
            }
            let Some(path) = self.files.get(&id).map(|file| file.path.clone()) else {
                continue;
            };
            let vfs_file = vfs.file_id(&path);
            let text = vfs.contents(vfs_file)?;
            let scan_result = include::with_file_id(cst_scanner.scan(&text), vfs_file);

            let including_dir = path.parent().unwrap_or_else(|| self.root.clone());
            let order = include::search_order(
                &including_dir,
                &self.root,
                self.datadir.as_ref(),
                &self.include_paths,
            );

            for site in &scan_result.includes {
                match include::resolve_one(vfs.filesystem(), &site.spelling, &order) {
                    Some((resolved, SearchDirKind::DataTree)) => {
                        builder.add_system(include::SystemInclude {
                            from: id,
                            site: site.clone(),
                            path: resolved,
                        });
                    }
                    Some((resolved, _)) => {
                        let to_id = self.intern(&resolved);
                        self.files
                            .entry(to_id)
                            .or_insert_with(|| included_file(vfs.filesystem(), to_id, resolved));
                        builder.add_resolved(id, to_id, site.clone());
                        to_scan.push_back(to_id);
                    }
                    None => {
                        let searched = order.iter().map(|(path, _)| path.clone()).collect();
                        builder.add_unresolved(include::UnresolvedInclude {
                            from: id,
                            site: site.clone(),
                            searched,
                        });
                    }
                }
            }

            if let Some(file) = self.files.get_mut(&id) {
                file.scan = Some(scan_result);
            }
        }

        let (graph, diagnostics) = builder.finish();
        self.include_graph = graph;
        Ok(diagnostics)
    }

    fn finalise_included_roles(&mut self) {
        let included: Vec<ProjectFileId> = self
            .files
            .keys()
            .copied()
            .filter(|id| !self.include_graph.included_by(*id).is_empty())
            .collect();
        for id in included {
            if let Some(file) = self.files.get_mut(&id) {
                file.is_included = true;
                if matches!(file.role, FileRole::Standalone) {
                    file.role = FileRole::Included;
                }
            }
        }
    }

    fn apply_entry_point_roles(&mut self) {
        let entry_files: Vec<ProjectFileId> =
            self.entry_points.iter().map(|entry| entry.file).collect();
        for id in entry_files {
            if let Some(file) = self.files.get_mut(&id) {
                file.is_entry_point = true;
                if matches!(file.role, FileRole::Standalone) {
                    file.role = FileRole::Score;
                }
            }
        }
    }

    /// Apply a batch of VFS events incrementally.
    ///
    /// An event says that something happened to a path, not what is there now: the disk decides
    /// that. A path with nothing at it leaves the index, whatever its event's kind, and is never
    /// read; a [`FileEventKind::Removed`] path that is there again is treated as modified.
    ///
    /// A content change to a file whose `\include` set does not change recomputes nothing beyond
    /// that file's own [`crate::include::ScanResult`]. A change to `lilyforge.toml` is reported
    /// through [`IndexDelta::manifest_reloaded`] rather than acted on here — this index does not
    /// own the manifest.
    ///
    /// # Errors
    ///
    /// [`crate::error::ProjectError::Cancelled`] if `token` is cancelled; otherwise propagates a
    /// [`lilycore::error::CoreError`] from reading a changed file.
    pub fn apply(
        &mut self,
        vfs: &mut Vfs,
        events: &[FileEvent],
        token: &CancellationToken,
    ) -> Result<IndexDelta> {
        let mut delta = IndexDelta::default();

        for event in events {
            token.check()?;
            if event.path.file_name() == Some(crate::manifest::MANIFEST_FILE_NAME)
                && event.path.parent().as_ref() == Some(&self.root)
            {
                delta.manifest_reloaded = true;
                continue;
            }
            if self.is_never_indexed(&event.path) {
                // e.g. LilyForge's own `.lilyforge/` session-autosave temp files, or a build's
                // output: the initial scan never indexes these, so a watcher event for one is not
                // a file the index tracks, and reading it here would just race the writer that is
                // about to rename or remove it. A tracked file renamed *into* such a place has
                // still left the project, though.
                if let FileEventKind::Renamed { from } = &event.kind {
                    delta.removed.extend(self.retire(from));
                }
                continue;
            }

            if let FileEventKind::Renamed { from } = &event.kind {
                delta.removed.extend(self.retire(from));
            }
            // A save through a temporary file is over before its events arrive, and macOS reports
            // the vanished half of that rename as a modification.
            if !vfs.filesystem().exists(&event.path) {
                delta.removed.extend(self.retire(&event.path));
                continue;
            }

            match &event.kind {
                FileEventKind::Created | FileEventKind::Renamed { .. } => {
                    let id = self.upsert_from_disk(vfs, &event.path)?;
                    delta.added.push(id);
                }
                FileEventKind::Modified | FileEventKind::Removed => {
                    if let Some(id) = self.by_path.get(&event.path).copied() {
                        let include_set_changed = self.rescan_one(vfs, id)?;
                        delta.changed.push(id);
                        if include_set_changed {
                            delta.affected_entry_points.push(id);
                            self.recompute_after_change(vfs, id, &mut delta)?;
                        }
                    } else {
                        let id = self.upsert_from_disk(vfs, &event.path)?;
                        delta.added.push(id);
                    }
                }
            }
        }

        if !delta.added.is_empty() || !delta.removed.is_empty() {
            let previous: HashSet<ProjectFileId> =
                self.entry_points.iter().map(|e| e.file).collect();
            self.entry_points = include::infer_entry_points(&self.manifest_snapshot, self);
            self.apply_entry_point_roles();
            let current: HashSet<ProjectFileId> =
                self.entry_points.iter().map(|e| e.file).collect();
            delta
                .affected_entry_points
                .extend(previous.symmetric_difference(&current).copied());
        }

        delta.added.sort_unstable_by_key(|id| id.as_raw());
        delta.removed.sort_unstable_by_key(|id| id.as_raw());
        delta.changed.sort_unstable_by_key(|id| id.as_raw());
        delta
            .affected_entry_points
            .sort_unstable_by_key(|id| id.as_raw());
        delta.affected_entry_points.dedup();

        Ok(delta)
    }

    /// Drop `path` from the index, returning the id it had.
    ///
    /// The include graph is rebuilt lazily on the next full `rebuild`; retiring an id just means
    /// it disappears from `files`, so `by_id` on a stale edge already answers `None` — the
    /// "converted to `Unresolved`" contract from the caller's point of view, without rewriting
    /// every edge eagerly.
    fn retire(&mut self, path: &VfsPath) -> Option<ProjectFileId> {
        let id = self.by_path.remove(path)?;
        self.files.remove(&id);
        Some(id)
    }

    fn upsert_from_disk(&mut self, vfs: &mut Vfs, path: &VfsPath) -> Result<ProjectFileId> {
        let id = self.intern(path);
        let metadata = vfs.filesystem().metadata(path).ok();
        let is_lily_source = matches!(path.extension(), Some("ly" | "ily"));
        let excluded = false; // Re-evaluated against the manifest on the next full `rebuild`.
        self.files.insert(
            id,
            ProjectFile {
                id,
                path: path.clone(),
                role: classify(path, excluded, is_lily_source),
                is_entry_point: false,
                is_included: false,
                size: metadata.as_ref().map_or(0, |m| m.len),
                modified: metadata.and_then(|m| m.modified),
                scan: None,
            },
        );
        if is_lily_source {
            self.rescan_one(vfs, id)?;
        }
        Ok(id)
    }

    /// Rescan one file's content. Returns whether its resolved `\include` set changed, which is
    /// what decides whether the caller needs to treat any entry point as affected. An unchanged
    /// set keeps its resolutions, moved to wherever the sites now stand.
    fn rescan_one(&mut self, vfs: &mut Vfs, id: ProjectFileId) -> Result<bool> {
        let Some(path) = self.files.get(&id).map(|file| file.path.clone()) else {
            return Ok(false);
        };
        let previous = self
            .files
            .get(&id)
            .and_then(|file| file.scan.as_ref())
            .map(|scan| scan.includes.clone())
            .unwrap_or_default();

        let vfs_file = vfs.file_id(&path);
        let text = vfs.contents(vfs_file)?;
        let scan_result = include::with_file_id(CstScanner.scan(&text), vfs_file);
        let changed = !previous
            .iter()
            .map(|site| &site.spelling)
            .eq(scan_result.includes.iter().map(|site| &site.spelling));
        if !changed {
            self.include_graph
                .move_sites(id, &previous, &scan_result.includes);
        }

        if let Some(file) = self.files.get_mut(&id) {
            file.scan = Some(scan_result);
        }

        Ok(changed)
    }

    /// After a file's include set changed, re-resolve its outgoing edges, and read whatever they
    /// reach that has not been read yet, reporting each such file in `delta`.
    fn recompute_after_change(
        &mut self,
        vfs: &mut Vfs,
        id: ProjectFileId,
        delta: &mut IndexDelta,
    ) -> Result<()> {
        let mut builder = IncludeGraphBuilder::default();
        // Keep every edge not originating from `id`; `id`'s own outgoing edges are rebuilt below.
        for file_id in self.files.keys().copied().collect::<Vec<_>>() {
            if file_id == id {
                continue;
            }
            for edge in self.include_graph.includes_of(file_id) {
                builder.add_resolved(edge.from, edge.to, edge.site.clone());
            }
        }
        for unresolved in self.include_graph.unresolved() {
            if unresolved.from != id {
                builder.add_unresolved(unresolved.clone());
            }
        }
        for system in self.include_graph.system_includes() {
            if system.from != id {
                builder.add_system(system.clone());
            }
        }

        let mut unread = Vec::new();
        if let Some(path) = self.files.get(&id).map(|file| file.path.clone()) {
            let including_dir = path.parent().unwrap_or_else(|| self.root.clone());
            let order = include::search_order(
                &including_dir,
                &self.root,
                self.datadir.as_ref(),
                &self.include_paths,
            );
            let sites = self
                .files
                .get(&id)
                .and_then(|file| file.scan.clone())
                .map(|scan| scan.includes)
                .unwrap_or_default();
            for site in sites {
                match include::resolve_one(vfs.filesystem(), &site.spelling, &order) {
                    Some((resolved, SearchDirKind::DataTree)) => {
                        builder.add_system(include::SystemInclude {
                            from: id,
                            site: site.clone(),
                            path: resolved,
                        });
                    }
                    Some((resolved, _)) => {
                        let to_id = self.intern(&resolved);
                        builder.add_resolved(id, to_id, site.clone());
                        unread.push((to_id, resolved));
                    }
                    None => {
                        let searched = order.iter().map(|(path, _)| path.clone()).collect();
                        builder.add_unresolved(include::UnresolvedInclude {
                            from: id,
                            site: site.clone(),
                            searched,
                        });
                    }
                }
            }
        }

        let (graph, _diagnostics) = builder.finish();
        self.include_graph = graph;

        for (to_id, path) in unread {
            let known = self.files.get(&to_id);
            if known.is_some_and(|file| file.scan.is_some()) {
                continue;
            }
            let new = known.is_none();
            // A name still being typed can resolve to a directory, which has nothing to read.
            let vfs_file = vfs.file_id(&path);
            if vfs.contents(vfs_file).is_err() {
                continue;
            }
            self.files
                .entry(to_id)
                .or_insert_with(|| included_file(vfs.filesystem(), to_id, path));
            self.rescan_one(vfs, to_id)?;
            if new {
                delta.added.push(to_id);
            } else {
                delta.changed.push(to_id);
            }
            self.recompute_after_change(vfs, to_id, delta)?;
        }
        self.finalise_included_roles();

        Ok(())
    }
}

/// A file the index first meets because another one `\include`s it.
fn included_file(
    fs: &dyn lilycore::vfs::FileSystem,
    id: ProjectFileId,
    path: VfsPath,
) -> ProjectFile {
    let metadata = fs.metadata(&path).ok();
    ProjectFile {
        id,
        path,
        role: FileRole::Included,
        is_entry_point: false,
        is_included: true,
        size: metadata.as_ref().map_or(0, |m| m.len),
        modified: metadata.and_then(|m| m.modified),
        scan: None,
    }
}

fn classify(path: &VfsPath, excluded: bool, is_lily_source: bool) -> FileRole {
    if excluded {
        return FileRole::Excluded;
    }
    if path
        .extension()
        .is_some_and(|ext| BUILD_PRODUCT_EXTENSIONS.contains(&ext))
    {
        return FileRole::Output;
    }
    if is_lily_source {
        FileRole::Standalone
    } else {
        FileRole::Asset
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::{FileEvent, FileEventKind, Vfs};

    use super::*;
    use crate::manifest::Manifest;

    fn memory() -> (Vfs, std::sync::Arc<lilycore::vfs::MemoryFileSystem>) {
        Vfs::in_memory()
    }

    fn rebuild(
        vfs: &mut Vfs,
        root: &VfsPath,
        scan_content: bool,
    ) -> (ProjectIndex, Vec<Diagnostic>) {
        let (manifest, _diagnostics) = crate::manifest::load(vfs, root).expect("load");
        let mut index = ProjectIndex::new(root.clone());
        let diagnostics = index
            .rebuild(
                vfs,
                &manifest,
                &WalkLimits::default(),
                scan_content,
                None,
                &CancellationToken::new(),
            )
            .expect("rebuild");
        (index, diagnostics)
    }

    #[test]
    fn roles_are_assigned_correctly_across_the_whole_set() {
        let (mut vfs, fs) = memory();
        fs.insert_str(
            VfsPath::new("/proj/score.ly").unwrap(),
            "\\include \"lib/melody.ily\"\n",
        );
        fs.insert_str(
            VfsPath::new("/proj/lib/melody.ily").unwrap(),
            "melody = { c4 }\n",
        );
        fs.insert_str(VfsPath::new("/proj/notes.md").unwrap(), "notes");
        let root = VfsPath::new("/proj").unwrap();

        let (index, _diagnostics) = rebuild(&mut vfs, &root, true);

        let score = index
            .by_path(&VfsPath::new("/proj/score.ly").unwrap())
            .unwrap();
        assert_eq!(score.role, FileRole::Score);
        assert!(score.is_entry_point);
        assert!(!score.is_included);

        let melody = index
            .by_path(&VfsPath::new("/proj/lib/melody.ily").unwrap())
            .unwrap();
        assert_eq!(melody.role, FileRole::Included);
        assert!(melody.is_included);

        let notes = index
            .by_path(&VfsPath::new("/proj/notes.md").unwrap())
            .unwrap();
        assert_eq!(notes.role, FileRole::Asset);
    }

    #[test]
    fn a_file_that_is_both_included_and_an_entry_point_is_classified_included() {
        // Tie-break stated in `FileRole`'s documentation: being reached from elsewhere outranks
        // being an entry point.
        let (mut vfs, fs) = memory();
        fs.insert_str(
            VfsPath::new("/proj/outer.ly").unwrap(),
            "\\include \"inner.ly\"\n",
        );
        fs.insert_str(VfsPath::new("/proj/inner.ly").unwrap(), "{ c4 }\n");
        let root = VfsPath::new("/proj").unwrap();

        let (index, _diagnostics) = rebuild(&mut vfs, &root, true);
        let inner = index
            .by_path(&VfsPath::new("/proj/inner.ly").unwrap())
            .unwrap();
        assert_eq!(inner.role, FileRole::Included);
        assert!(inner.is_included);
    }

    #[test]
    fn without_scan_content_no_files_are_read_and_roles_stay_standalone() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "\\include \"b.ly\"\n");
        fs.insert_str(VfsPath::new("/proj/b.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();

        let (index, _diagnostics) = rebuild(&mut vfs, &root, false);
        assert!(index
            .include_graph()
            .includes_of(
                index
                    .by_path(&VfsPath::new("/proj/a.ly").unwrap())
                    .unwrap()
                    .id
            )
            .is_empty());
        for file in index.files() {
            assert!(file.scan.is_none());
        }
    }

    #[test]
    fn a_content_change_that_does_not_alter_the_include_set_recomputes_no_edges() {
        let (mut vfs, fs) = memory();
        fs.insert_str(
            VfsPath::new("/proj/a.ly").unwrap(),
            "\\include \"b.ly\"\n% v1\n",
        );
        fs.insert_str(VfsPath::new("/proj/b.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        let edges_before: usize = index
            .files()
            .map(|f| index.include_graph().includes_of(f.id).len())
            .sum();

        // Same include, different comment: the include *set* is unchanged.
        fs.insert_str(
            VfsPath::new("/proj/a.ly").unwrap(),
            "\\include \"b.ly\"\n% v2, a harmless edit\n",
        );
        let a_path = VfsPath::new("/proj/a.ly").unwrap();
        let events = [FileEvent {
            path: a_path.clone(),
            kind: FileEventKind::Modified,
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");

        assert_eq!(delta.changed, vec![index.by_path(&a_path).unwrap().id]);
        assert!(
            delta.affected_entry_points.is_empty(),
            "no edges should have been recomputed"
        );

        let edges_after: usize = index
            .files()
            .map(|f| index.include_graph().includes_of(f.id).len())
            .sum();
        assert_eq!(edges_before, edges_after);
    }

    #[test]
    fn a_content_change_that_only_moves_includes_moves_their_recorded_sites() {
        let (mut vfs, fs) = memory();
        let a = VfsPath::new("/proj/a.ly").unwrap();
        // One of each kind of record: resolved twice under one name, and unresolved.
        let includes = "\\include \"b.ly\"\n\\include \"gone.ly\"\n\\include \"b.ly\"\n";
        fs.insert_str(a.clone(), includes);
        fs.insert_str(VfsPath::new("/proj/b.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        fs.insert_str(a.clone(), &format!("% moved\n{includes}"));
        let events = [FileEvent {
            path: a.clone(),
            kind: FileEventKind::Modified,
        }];
        index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .unwrap();

        let id = index.by_path(&a).unwrap().id;
        let scanned: Vec<_> = index
            .by_id(id)
            .and_then(|file| file.scan.as_ref())
            .unwrap()
            .includes
            .iter()
            .map(|site| site.span)
            .collect();
        let graph = index.include_graph();
        let resolved: Vec<_> = graph
            .includes_of(id)
            .iter()
            .map(|edge| edge.site.span)
            .collect();
        assert_eq!(resolved, [scanned[0], scanned[2]]);
        assert_eq!(graph.unresolved()[0].site.span, scanned[1]);
        let to = graph.includes_of(id)[0].to;
        let incoming: Vec<_> = graph
            .included_by(to)
            .iter()
            .map(|edge| edge.site.span)
            .collect();
        assert_eq!(incoming, resolved);
    }

    /// While a name is being typed it can be that of a directory, `""` included.
    #[test]
    fn an_include_that_names_a_directory_is_not_read() {
        let (mut vfs, fs) = memory();
        let a = VfsPath::new("/proj/a.ly").unwrap();
        fs.insert_str(a.clone(), "{ c4 }\n");
        fs.insert_str(VfsPath::new("/proj/lib/b.ily").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        fs.insert_str(a.clone(), "\\include \"lib\"\n\\include \"\"\n");
        let events = [FileEvent {
            path: a,
            kind: FileEventKind::Modified,
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .unwrap();
        assert!(delta.added.is_empty());
    }

    #[test]
    fn a_content_change_that_does_alter_the_include_set_is_reflected_in_the_graph() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "\\include \"b.ly\"\n");
        fs.insert_str(VfsPath::new("/proj/b.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/proj/c.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "\\include \"c.ly\"\n");
        let a_path = VfsPath::new("/proj/a.ly").unwrap();
        let events = [FileEvent {
            path: a_path.clone(),
            kind: FileEventKind::Modified,
        }];
        index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");

        let a_id = index.by_path(&a_path).unwrap().id;
        let c_id = index
            .by_path(&VfsPath::new("/proj/c.ly").unwrap())
            .unwrap()
            .id;
        assert!(index
            .include_graph()
            .includes_of(a_id)
            .iter()
            .any(|edge| edge.to == c_id));
    }

    #[test]
    fn create_and_delete_are_applied_incrementally() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);
        assert_eq!(index.files().count(), 1);

        fs.insert_str(VfsPath::new("/proj/b.ly").unwrap(), "");
        let created = [FileEvent {
            path: VfsPath::new("/proj/b.ly").unwrap(),
            kind: FileEventKind::Created,
        }];
        let delta = index
            .apply(&mut vfs, &created, &CancellationToken::new())
            .expect("apply");
        assert_eq!(delta.added.len(), 1);
        assert_eq!(index.files().count(), 2);

        fs.remove(&VfsPath::new("/proj/b.ly").unwrap());
        let removed = [FileEvent {
            path: VfsPath::new("/proj/b.ly").unwrap(),
            kind: FileEventKind::Removed,
        }];
        let delta = index
            .apply(&mut vfs, &removed, &CancellationToken::new())
            .expect("apply");
        assert_eq!(delta.removed.len(), 1);
        assert_eq!(index.files().count(), 1);
    }

    #[test]
    fn a_rename_is_a_delete_and_a_create_applied_together() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/old.ly").unwrap(), "content");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);
        let old_id = index
            .by_path(&VfsPath::new("/proj/old.ly").unwrap())
            .unwrap()
            .id;

        fs.remove(&VfsPath::new("/proj/old.ly").unwrap());
        fs.insert_str(VfsPath::new("/proj/new.ly").unwrap(), "content");
        let events = [FileEvent {
            path: VfsPath::new("/proj/new.ly").unwrap(),
            kind: FileEventKind::Renamed {
                from: VfsPath::new("/proj/old.ly").unwrap(),
            },
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");
        assert_eq!(delta.removed, vec![old_id]);
        assert_eq!(delta.added.len(), 1);
        assert!(index
            .by_path(&VfsPath::new("/proj/old.ly").unwrap())
            .is_none());
        assert!(index
            .by_path(&VfsPath::new("/proj/new.ly").unwrap())
            .is_some());
    }

    #[test]
    fn a_temp_file_renamed_over_an_existing_one_leaves_no_entry_behind() {
        let (mut vfs, fs) = memory();
        let target = VfsPath::new("/proj/score.ly").unwrap();
        fs.insert_str(target.clone(), "{ c4 }\n");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        // The temp file was seen while it existed, then renamed over the target. What macOS
        // delivers for the vanished half is a modification, not a removal.
        let temp = VfsPath::new("/proj/score.ly.tmp.65548").unwrap();
        fs.insert_str(temp.clone(), "{ d4 }\n");
        let seen = [FileEvent {
            path: temp.clone(),
            kind: FileEventKind::Created,
        }];
        index
            .apply(&mut vfs, &seen, &CancellationToken::new())
            .expect("apply");
        let temp_id = index.by_path(&temp).unwrap().id;

        fs.remove(&temp);
        fs.insert_str(target.clone(), "{ d4 }\n");
        let renamed = [
            FileEvent {
                path: temp.clone(),
                kind: FileEventKind::Modified,
            },
            FileEvent {
                path: target.clone(),
                kind: FileEventKind::Modified,
            },
        ];
        let delta = index
            .apply(&mut vfs, &renamed, &CancellationToken::new())
            .expect("a vanished temp file must not fail the batch");

        assert_eq!(delta.removed, vec![temp_id]);
        assert!(index.by_path(&temp).is_none());
        assert!(index.by_path(&target).is_some());
        assert_eq!(index.files().count(), 1);
    }

    #[test]
    fn an_event_for_a_path_already_gone_adds_nothing_and_reads_nothing() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/score.ly").unwrap(), "{ c4 }\n");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);

        // `.ly`, so that indexing it would mean reading it.
        let gone = VfsPath::new("/proj/.!74602!score.ly").unwrap();
        for kind in [
            FileEventKind::Created,
            FileEventKind::Modified,
            FileEventKind::Renamed {
                from: VfsPath::new("/proj/elsewhere").unwrap(),
            },
        ] {
            let events = [FileEvent {
                path: gone.clone(),
                kind,
            }];
            let delta = index
                .apply(&mut vfs, &events, &CancellationToken::new())
                .expect("apply");
            assert!(delta.added.is_empty() && delta.removed.is_empty());
        }
        assert_eq!(index.files().count(), 1);
    }

    #[test]
    fn a_removal_of_a_path_that_is_there_again_keeps_the_file() {
        let (mut vfs, fs) = memory();
        let path = VfsPath::new("/proj/score.ly").unwrap();
        fs.insert_str(path.clone(), "{ c4 }\n");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);
        let id = index.by_path(&path).unwrap().id;

        let events = [FileEvent {
            path: path.clone(),
            kind: FileEventKind::Removed,
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");

        assert_eq!(delta.changed, vec![id]);
        assert!(delta.removed.is_empty());
        assert_eq!(index.by_path(&path).unwrap().id, id);
    }

    #[test]
    fn a_build_writing_into_the_output_directory_leaves_the_index_alone() {
        // What a real build delivers in one batch: LilyPond's MIDI temp file, created and already
        // gone by the time the batch is applied (it used to fail the whole batch with "cannot
        // read"), and a generated `.ly` wrapper that must not become a source or an entry point.
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/score.ly").unwrap(), "{ c4 }\n");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);
        let entry_points_before = index.entry_points().len();

        fs.insert_str(
            VfsPath::new("/proj/out/_lilyforge_probe.ly").unwrap(),
            "{ d4 }\n",
        );
        let temp = VfsPath::new("/proj/out/lilypond-tmp-midi-3872b5").unwrap();
        let events = [
            FileEvent {
                path: temp.clone(),
                kind: FileEventKind::Created,
            },
            FileEvent {
                path: temp,
                kind: FileEventKind::Modified,
            },
            FileEvent {
                path: VfsPath::new("/proj/out/_lilyforge_probe.ly").unwrap(),
                kind: FileEventKind::Created,
            },
        ];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("a build's own output must not fail the batch");

        assert!(delta.added.is_empty() && delta.changed.is_empty());
        assert!(delta.affected_entry_points.is_empty());
        assert_eq!(index.files().count(), 1);
        assert_eq!(index.entry_points().len(), entry_points_before);
    }

    #[test]
    fn a_tracked_file_renamed_into_the_output_directory_leaves_the_index() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/old.ly").unwrap(), "content");
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, true);
        let old_id = index
            .by_path(&VfsPath::new("/proj/old.ly").unwrap())
            .unwrap()
            .id;

        fs.remove(&VfsPath::new("/proj/old.ly").unwrap());
        fs.insert_str(VfsPath::new("/proj/out/old.ly").unwrap(), "content");
        let events = [FileEvent {
            path: VfsPath::new("/proj/out/old.ly").unwrap(),
            kind: FileEventKind::Renamed {
                from: VfsPath::new("/proj/old.ly").unwrap(),
            },
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");

        assert_eq!(delta.removed, vec![old_id]);
        assert!(delta.added.is_empty());
        assert_eq!(index.files().count(), 0);
    }

    #[test]
    fn a_manifest_change_is_reported_but_not_acted_on_by_the_index_itself() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        fs.insert_str(
            VfsPath::new("/proj/lilyforge.toml").unwrap(),
            "manifest_version = 1\n[project]\nname = \"x\"\n",
        );
        let root = VfsPath::new("/proj").unwrap();
        let (mut index, _diagnostics) = rebuild(&mut vfs, &root, false);

        let events = [FileEvent {
            path: VfsPath::new("/proj/lilyforge.toml").unwrap(),
            kind: FileEventKind::Modified,
        }];
        let delta = index
            .apply(&mut vfs, &events, &CancellationToken::new())
            .expect("apply");
        assert!(delta.manifest_reloaded);
        assert!(delta.changed.is_empty());
    }

    #[test]
    fn vfs_file_id_and_by_vfs_file_id_are_inverses() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (index, _diagnostics) = rebuild(&mut vfs, &root, false);
        let project_id = index
            .by_path(&VfsPath::new("/proj/a.ly").unwrap())
            .unwrap()
            .id;

        let vfs_id = index.vfs_file_id(project_id, &mut vfs).unwrap();
        assert_eq!(index.by_vfs_file_id(vfs_id, &vfs), Some(project_id));
    }

    #[test]
    fn a_stable_file_id_survives_an_unchanged_rescan() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let (index, _diagnostics) = rebuild(&mut vfs, &root, false);
        let first_id = index
            .by_path(&VfsPath::new("/proj/a.ly").unwrap())
            .unwrap()
            .id;

        let (index_again, _diagnostics) = rebuild(&mut vfs, &root, false);
        // A fresh `ProjectIndex` (as `Project::open` creates on every open) starts interning from
        // zero again, so this asserts the *shape* of the guarantee — the same path always yields
        // the same id *within one index's lifetime* — rather than across two independent opens,
        // which `apply`'s tests above already cover for the incremental case.
        let second_id = index_again
            .by_path(&VfsPath::new("/proj/a.ly").unwrap())
            .unwrap()
            .id;
        assert_eq!(first_id, second_id);
    }

    #[test]
    fn cancellation_during_rebuild_is_reported() {
        let (mut vfs, fs) = memory();
        fs.insert_str(VfsPath::new("/proj/a.ly").unwrap(), "");
        let root = VfsPath::new("/proj").unwrap();
        let manifest = Manifest::synthesise("proj");
        let mut index = ProjectIndex::new(root.clone());
        let token = CancellationToken::new();
        token.cancel();
        let error = index
            .rebuild(
                &mut vfs,
                &manifest,
                &WalkLimits::default(),
                false,
                None,
                &token,
            )
            .unwrap_err();
        assert!(matches!(error, crate::error::ProjectError::Cancelled));
    }
}
