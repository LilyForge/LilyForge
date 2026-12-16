// SPDX-License-Identifier: MIT OR Apache-2.0

//! The domain model: what a project *is*, and the identity of the files inside it.
//!
//! [`Workspace`] holds one or more [`Project`]s open together; a [`Project`] is a root directory
//! plus its [`Manifest`], its [`ProjectIndex`]
//! and its entry points. [`ProjectFileId`] is the identity that survives a rescan: interned once
//! per path, retired on delete, never reused for a different path.
//!
//! [`ProjectIndex`]: crate::index::ProjectIndex

use camino::Utf8PathBuf;
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::Diagnostic;
use lilycore::vfs::{FileEvent, Vfs, VfsPath};
use lilytool::registry::VersionRequirement;

use crate::error::{ProjectError, Result};
use crate::include::CompilationUnit;
use crate::index::{IndexDelta, ProjectIndex};
use crate::manifest::Manifest;
use crate::scan::WalkLimits;

lilycore::id! {
    /// Identifies one file within a single [`Project`].
    ///
    /// Interned per project on the file's canonicalised [`VfsPath`] and stable across rescans: a
    /// file that is scanned, left unchanged and scanned again keeps its id, and a file deleted and
    /// recreated at the same path also keeps its id — the id identifies a *path*, not an inode. A
    /// rename is modelled as a delete of the old id and the interning of a new one; `lilyproject`
    /// does not attempt to track renames by content similarity (`docs/PROJECTS.md`).
    ///
    /// Distinct from [`lilycore::id::FileId`]: a `FileId` identifies a text buffer in the shared
    /// [`Vfs`], scoped to the whole workspace session, while a `ProjectFileId` identifies a file's
    /// membership and role within *one* [`Project`]. The same [`VfsPath`] has one `FileId` in the
    /// `Vfs` and, if it belongs to more than one open project (a shared library directory included
    /// by two scores in different projects), a different `ProjectFileId` in each. Convert between
    /// them through [`ProjectIndex::vfs_file_id`] and [`ProjectIndex::by_vfs_file_id`].
    pub struct ProjectFileId;
}

/// What a file is, for the purpose of a project.
///
/// A file may be *both* included by another file and a plausible entry point — a score that
/// nothing else includes, but which itself is `\include`d nowhere either, is both. `role` records
/// the primary classification for display and filtering; [`ProjectFile::is_entry_point`] and
/// [`ProjectFile::is_included`] carry the two flags independently. The tie-break, applied in
/// [`ProjectIndex`]: a file matched by `files.exclude` or `.gitignore` is always `Excluded`,
/// outranking every other role; short of that, a file inside the output directory is `Output`;
/// short of that, a recognised LilyPond source that is included by another file is `Included` even
/// when it is also an entry point, because "this file's content is reached from elsewhere" is the
/// more surprising fact to hide.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileRole {
    /// A `.ly` file that is an entry point and is not reached by any `\include` in this project.
    Score,
    /// Reached only through an `\include` from another file in this project.
    Included,
    /// A `.ly`/`.ily` file that is neither included nor a plausible entry point.
    Standalone,
    /// Inside the configured output directory, or a build product recognised by extension.
    Output,
    /// A non-LilyPond file that is part of the project: images, `.md`, fonts.
    Asset,
    /// Matched by `files.exclude` or by `.gitignore`.
    Excluded,
}

/// One file inside a [`Project`].
#[derive(Debug, Clone)]
pub struct ProjectFile {
    /// This file's stable identity within the project.
    pub id: ProjectFileId,
    /// Its path, absolute.
    pub path: VfsPath,
    /// Its primary classification.
    pub role: FileRole,
    /// Whether the manifest declares it, or entry-point inference selected it.
    pub is_entry_point: bool,
    /// Whether some other file in the project `\include`s it.
    pub is_included: bool,
    /// Its size in bytes, as of the last scan.
    pub size: u64,
    /// Its modification time, as of the last scan, when the filesystem reports one.
    pub modified: Option<std::time::SystemTime>,
    /// The result of scanning its content for `\include` and `\version`, when this file is a
    /// recognised LilyPond source and content scanning has run. `None` for an [`FileRole::Asset`],
    /// an [`FileRole::Excluded`] file, or a source file whose content has not been scanned yet
    /// because only the metadata-only phase of `Project::open`'s scan has run.
    pub scan: Option<crate::include::ScanResult>,
}

/// Where an [`EntryPoint`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryPointOrigin {
    /// Named in the manifest's `[[entry]]` table.
    Declared,
    /// Selected by the entry-point ranking (see `crate::include::infer_entry_points`).
    Inferred,
}

/// A file that can be compiled on its own.
#[derive(Debug, Clone)]
pub struct EntryPoint {
    /// The file.
    pub file: ProjectFileId,
    /// Its display name: the manifest's `name`, or the file's own name when inferred.
    pub name: String,
    /// Whether the manifest declared it or inference found it.
    pub origin: EntryPointOrigin,
    /// Its rank among entry points; lower is more prominent. Manifest entries are always rank `0`,
    /// in manifest order; inferred entries rank from `1` by the inference rules.
    pub rank: u32,
    /// What kind of output it produces, when the manifest's `[[entry]].role` says Always `None` for
    /// an inferred entry point: a role is a statement, and inference has nothing to base one on.
    pub role: Option<crate::manifest::TargetRole>,
}

/// Options controlling how a [`Project`] is opened.
#[derive(Debug, Clone, Default)]
pub struct OpenOptions {
    /// Bounds on the workspace walk. See [`WalkLimits`].
    pub walk_limits: WalkLimits,
    /// Whether to scan file content (for `\include` and `\version`) as part of opening.
    ///
    /// `false` by default: a caller that only wants the file tree — `lilyforge project files` —
    /// should not pay for reading every source file. `lilyforge project includes` sets this.
    pub scan_content: bool,
    /// The data tree of the toolchain that would build this project, used to resolve an
    /// `\include` that LilyPond would find in its own `ly`/`ps`/`scm`/`fonts` directories.
    /// `None` when no toolchain is available or selected yet: those includes are then reported as
    /// [`crate::include::UnresolvedInclude`] rather than guessed at.
    pub datadir: Option<VfsPath>,
}

/// A root directory, its manifest, its file index and its entry points.
#[derive(Debug)]
pub struct Project {
    root: VfsPath,
    manifest: Manifest,
    index: ProjectIndex,
    entry_points: Vec<EntryPoint>,
}

impl Project {
    /// Open `root` as a project: load or synthesise its manifest, scan its files, resolve the
    /// include graph when `opts.scan_content` asks for it, and infer entry points.
    ///
    /// Returns the opened project together with every diagnostic collected along the way —
    /// manifest defects, unresolved includes' notes, cycle warnings. A defect in the manifest or an
    /// unresolved include is never a reason to fail; the only failures are a root that does not
    /// exist, is not a directory, or a scan that overruns its bounds.
    ///
    /// # Errors
    ///
    /// [`ProjectError::RootNotFound`] or [`ProjectError::NotADirectory`] if `root` is unusable;
    /// [`ProjectError::WalkLimitExceeded`] if the scan overruns `opts.walk_limits`;
    /// [`ProjectError::Cancelled`] if `token` is cancelled first.
    ///
    /// Takes `vfs: &mut Vfs`, not `&Vfs`: interning the [`lilycore::id::FileId`]s that manifest and
    /// source-file diagnostics need requires [`Vfs::file_id`], which takes `&mut Vfs`. See
    /// `docs/PROJECTS.md` §10.
    pub fn open(
        root: &VfsPath,
        vfs: &mut Vfs,
        opts: &OpenOptions,
        token: &CancellationToken,
    ) -> Result<(Self, Vec<Diagnostic>)> {
        if !vfs.filesystem().exists(root) {
            return Err(ProjectError::RootNotFound { path: root.clone() });
        }
        if vfs.filesystem().metadata(root)?.kind != lilycore::vfs::FileKind::Directory {
            return Err(ProjectError::NotADirectory { path: root.clone() });
        }

        let mut diagnostics = Vec::new();
        let (manifest, manifest_diagnostics) = crate::manifest::load(vfs, root)?;
        diagnostics.extend(manifest_diagnostics);

        let mut index = ProjectIndex::new(root.clone());
        let scan_diagnostics = index.rebuild(
            vfs,
            &manifest,
            &opts.walk_limits,
            opts.scan_content,
            opts.datadir.clone(),
            token,
        )?;
        diagnostics.extend(scan_diagnostics);

        let entry_points = index.entry_points().to_vec();

        let project = Self {
            root: root.clone(),
            manifest,
            index,
            entry_points,
        };
        Ok((project, diagnostics))
    }

    /// The project root.
    #[must_use]
    pub fn root(&self) -> &VfsPath {
        &self.root
    }

    /// The resolved manifest: real if `lilyforge.toml` existed, synthesised otherwise.
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// The file index.
    #[must_use]
    pub const fn index(&self) -> &ProjectIndex {
        &self.index
    }

    /// The file index, mutably — for [`ProjectIndex::apply`].
    pub fn index_mut(&mut self) -> &mut ProjectIndex {
        &mut self.index
    }

    /// Every entry point, manifest-declared ones first in manifest order, then inferred ones by
    /// rank.
    #[must_use]
    pub fn entry_points(&self) -> &[EntryPoint] {
        &self.entry_points
    }

    /// Refresh the cached entry-point list from the index. Called after
    /// [`ProjectIndex::apply`] when the delta names an affected entry point.
    pub fn refresh_entry_points(&mut self) {
        self.entry_points = self.index.entry_points().to_vec();
    }

    /// Apply a batch of file-system events to the index **and** refresh the cached entry points,
    /// which the index alone leaves as they were when the project was opened.
    ///
    /// Prefer this to `index_mut().apply(..)`: that pair is easy to leave half done, and a project
    /// opened before its first `.ly` file existed would then never offer a build target.
    ///
    /// # Errors
    ///
    /// [`ProjectIndex::apply`]'s.
    pub fn apply_events(
        &mut self,
        vfs: &mut Vfs,
        events: &[FileEvent],
        token: &CancellationToken,
    ) -> Result<IndexDelta> {
        let delta = self.index.apply(vfs, events, token)?;
        self.refresh_entry_points();
        Ok(delta)
    }

    /// The default entry point: the manifest's `default = true`, or the rank-`0` candidate, or
    /// `None` when the project has no entry point at all — a library of `.ily` files, which is a
    /// normal state and not an error.
    #[must_use]
    pub fn default_entry_point(&self) -> Option<&EntryPoint> {
        self.entry_points
            .iter()
            .find(|entry| matches!(entry.origin, EntryPointOrigin::Declared) && entry.rank == 0)
            .or_else(|| self.entry_points.first())
    }

    /// The compilation unit for `entry`: the transitive closure of its resolved includes, in
    /// deterministic order. `None` if `entry` is not a file this project knows about.
    #[must_use]
    pub fn compilation_unit(&self, entry: ProjectFileId) -> Option<CompilationUnit> {
        self.index.by_id(entry)?;
        Some(self.index.include_graph().compilation_unit_of(entry))
    }

    /// Every `include.paths` entry from the manifest, resolved to an absolute path against the
    /// project root — never a relative string, per the empirical finding in `docs/PROJECTS.md` that
    /// LilyPond stores `-I` entries verbatim and a relative one resolves nothing.
    #[must_use]
    pub fn include_paths(&self) -> Vec<VfsPath> {
        self.manifest
            .include_paths()
            .iter()
            .filter_map(|relative| resolve_against(&self.root, relative))
            .collect()
    }

    /// The output directory, resolved against the project root.
    #[must_use]
    pub fn output_dir(&self) -> VfsPath {
        resolve_against(&self.root, self.manifest.output_dir()).unwrap_or_else(|| self.root.clone())
    }

    /// The LilyPond version the manifest asks for. `VersionRequirement::Newest` when the manifest
    /// says nothing.
    #[must_use]
    pub fn toolchain_requirement(&self) -> VersionRequirement {
        self.manifest.lilypond_requirement()
    }
}

/// Resolve a manifest-relative path string against a project root, refusing anything that would
/// escape it in a way [`VfsPath::join`] cannot express (an absolute path on the wrong platform, for
/// instance). Returns `None` rather than a hard failure: a bad `include.paths` entry becomes an
/// empty include-path list entry that is silently skipped, and is exactly the kind of manifest
/// defect manifest parsing already reports separately as a diagnostic.
fn resolve_against(root: &VfsPath, relative: &Utf8PathBuf) -> Option<VfsPath> {
    root.join(relative).ok()
}

/// One or more project roots opened together, sharing a [`Vfs`].
///
/// A workspace has no manifest of its own; the CLI usually opens a workspace of exactly one
/// project, and the IDE opens as many as the user has folders open.
#[derive(Debug)]
pub struct Workspace {
    vfs: Vfs,
    projects: Vec<Project>,
}

impl Workspace {
    /// A workspace with no projects open yet, over `vfs`.
    #[must_use]
    pub const fn new(vfs: Vfs) -> Self {
        Self {
            vfs,
            projects: Vec::new(),
        }
    }

    /// Open `root` as a project with default options and add it to the workspace.
    ///
    /// # Errors
    ///
    /// As [`Project::open`].
    ///
    /// # Panics
    ///
    /// Never, in practice: the internal lookup of the just-pushed project always finds it.
    pub fn add_project(
        &mut self,
        root: &VfsPath,
        token: &CancellationToken,
    ) -> Result<(&Project, Vec<Diagnostic>)> {
        self.add_project_with_options(root, &OpenOptions::default(), token)
    }

    /// Open `root` as a project with `opts` and add it to the workspace.
    ///
    /// This is [`add_project`](Self::add_project) with the options made explicit — in particular,
    /// a caller that needs a content-scanned [`IncludeGraph`](crate::include::IncludeGraph) (a
    /// resolved cross-file edge for every `\include`, not merely the file list) passes
    /// `OpenOptions { scan_content: true, .. }` here, since `add_project` itself hardcodes
    /// [`OpenOptions::default`] (`scan_content: false`) to keep a plain directory listing cheap for
    /// callers that do not need it.
    ///
    /// # Errors
    ///
    /// As [`Project::open`].
    ///
    /// # Panics
    ///
    /// Never, in practice: the internal lookup of the just-pushed project always finds it.
    pub fn add_project_with_options(
        &mut self,
        root: &VfsPath,
        opts: &OpenOptions,
        token: &CancellationToken,
    ) -> Result<(&Project, Vec<Diagnostic>)> {
        let (project, diagnostics) = Project::open(root, &mut self.vfs, opts, token)?;
        self.projects.push(project);
        #[allow(clippy::unwrap_used)] // just pushed, so `last` is `Some`.
        let project = self.projects.last().unwrap();
        Ok((project, diagnostics))
    }

    /// Every project open in this workspace.
    #[must_use]
    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    /// Every project open in this workspace, mutably — needed to drive
    /// [`ProjectIndex::apply`](crate::index::ProjectIndex::apply) (via
    /// [`Project::index_mut`]) as VFS events arrive.
    pub fn projects_mut(&mut self) -> &mut [Project] {
        &mut self.projects
    }

    /// The virtual filesystem, mutably — needed alongside [`projects_mut`](Self::projects_mut) to
    /// apply overlay edits and re-resolve VFS `FileId`s during incremental updates.
    pub fn vfs_mut(&mut self) -> &mut Vfs {
        &mut self.vfs
    }

    /// The project at `index` and the shared VFS, mutably, at once.
    ///
    /// A caller resolving `ProjectFileId`s to VFS `FileId`s while also reading the project's
    /// index — [`index::ProjectIndex::vfs_file_id`](crate::index::ProjectIndex::vfs_file_id)
    /// needs exactly this shape — cannot get there through [`projects_mut`](Self::projects_mut)
    /// and [`vfs_mut`](Self::vfs_mut) called separately: the first call's exclusive borrow of
    /// `self` would still be live when the second is attempted. This method borrows both
    /// disjoint fields at once, in the one place (`Self`'s own methods) that can see both.
    pub fn project_and_vfs_mut(&mut self, index: usize) -> Option<(&mut Project, &mut Vfs)> {
        let project = self.projects.get_mut(index)?;
        Some((project, &mut self.vfs))
    }

    /// The shared virtual filesystem.
    #[must_use]
    pub const fn vfs(&self) -> &Vfs {
        &self.vfs
    }

    /// The project whose root contains `path`, when one is open. If more than one project's root
    /// contains `path` — a project nested inside another — the one with the longer (more specific)
    /// root wins.
    #[must_use]
    pub fn project_containing(&self, path: &VfsPath) -> Option<&Project> {
        self.projects
            .iter()
            .filter(|project| path.starts_with(project.root()) || path == project.root())
            .max_by_key(|project| project.root().as_str().len())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    fn memory_workspace() -> (Vfs, std::sync::Arc<lilycore::vfs::MemoryFileSystem>) {
        Vfs::in_memory()
    }

    #[test]
    fn opening_a_missing_root_is_a_typed_error() {
        let (mut vfs, _fs) = memory_workspace();
        let token = CancellationToken::new();
        let root = VfsPath::new("/nope").unwrap();
        let error = Project::open(&root, &mut vfs, &OpenOptions::default(), &token).unwrap_err();
        assert!(matches!(error, ProjectError::RootNotFound { .. }));
    }

    #[test]
    fn opening_a_file_as_a_root_is_a_typed_error() {
        let (mut vfs, fs) = memory_workspace();
        fs.insert_str(VfsPath::new("/proj").unwrap(), "not a directory");
        let token = CancellationToken::new();
        let root = VfsPath::new("/proj").unwrap();
        let error = Project::open(&root, &mut vfs, &OpenOptions::default(), &token).unwrap_err();
        assert!(matches!(error, ProjectError::NotADirectory { .. }));
    }

    #[test]
    fn a_folder_with_no_manifest_opens_with_a_synthesised_one() {
        let (mut vfs, fs) = memory_workspace();
        fs.insert_str(
            VfsPath::new("/proj/score.ly").unwrap(),
            "\\version \"2.24.0\"\n",
        );
        let token = CancellationToken::new();
        let root = VfsPath::new("/proj").unwrap();
        let (project, _diagnostics) =
            Project::open(&root, &mut vfs, &OpenOptions::default(), &token).unwrap();
        assert!(project.manifest().is_synthetic());
        assert_eq!(project.manifest().name(), "proj");
    }

    #[test]
    fn a_file_created_after_opening_becomes_an_entry_point() {
        let (mut vfs, fs) = memory_workspace();
        fs.insert_str(VfsPath::new("/proj/lib.ily").unwrap(), "");
        let token = CancellationToken::new();
        let root = VfsPath::new("/proj").unwrap();
        let (mut project, _diagnostics) =
            Project::open(&root, &mut vfs, &OpenOptions::default(), &token).unwrap();
        assert!(project.default_entry_point().is_none());

        let created = VfsPath::new("/proj/test.ly").unwrap();
        fs.insert_str(created.clone(), "\\version \"2.24.0\"\n");
        let events = [FileEvent {
            path: created,
            kind: lilycore::vfs::FileEventKind::Created,
        }];
        project.apply_events(&mut vfs, &events, &token).unwrap();

        let entry = project
            .default_entry_point()
            .expect("test.ly is now the entry point");
        assert_eq!(entry.name, "test.ly");
    }

    #[test]
    fn workspace_finds_the_most_specific_project_containing_a_path() {
        let (vfs, fs) = memory_workspace();
        fs.insert_str(VfsPath::new("/w/outer/a.ly").unwrap(), "");
        fs.insert_str(VfsPath::new("/w/outer/inner/b.ly").unwrap(), "");
        let mut workspace = Workspace::new(vfs);
        let token = CancellationToken::new();
        workspace
            .add_project(&VfsPath::new("/w/outer").unwrap(), &token)
            .unwrap();
        workspace
            .add_project(&VfsPath::new("/w/outer/inner").unwrap(), &token)
            .unwrap();

        let found = workspace
            .project_containing(&VfsPath::new("/w/outer/inner/b.ly").unwrap())
            .unwrap();
        assert_eq!(found.root().as_str(), "/w/outer/inner");
    }
}
