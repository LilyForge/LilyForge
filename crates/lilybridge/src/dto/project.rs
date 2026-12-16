// SPDX-License-Identifier: MIT OR Apache-2.0

//! The `project` domain: [`ProjectSummaryDto`], [`EntryPointDto`], [`IncludeGraphDto`],
//! [`ProjectFileDto`], [`FileTreeDto`].
//!
//! `lilyproject` itself carries no `schema` feature — its own rustdoc records why
//! (`Manifest` embeds a `lilytool::registry::VersionRequirement`, which does not implement
//! `schemars::JsonSchema`) — so, like [`crate::dto::build`], every type here is a full mirror with
//! an explicit projection.

use std::collections::HashSet;

use camino::Utf8Path;
use lilycore::text::{LineEnding, PositionEncoding, Text};
use lilycore::vfs::VfsPath;
use lilyproject::include::{IncludeEdge, UnresolvedInclude};
use lilyproject::model::{EntryPoint, EntryPointOrigin, FileRole, Project, ProjectFile};
use lilyproject::vcs::{FileStatus, RepositoryStatus, VcsStatus};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::dto::diagnostic::{PositionDto, RangeDto};

/// Where a [`Project`]'s manifest came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum ManifestOriginDto {
    /// A real `lilyforge.toml` was found and parsed.
    Real,
    /// No manifest file existed; one was synthesised from the directory name.
    Synthetic,
}

/// Where an [`EntryPoint`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum EntryPointOriginDto {
    /// Named in the manifest's `[[entry]]` table.
    Declared,
    /// Selected by entry-point inference.
    Inferred,
}

impl From<EntryPointOrigin> for EntryPointOriginDto {
    fn from(origin: EntryPointOrigin) -> Self {
        match origin {
            EntryPointOrigin::Declared => Self::Declared,
            EntryPointOrigin::Inferred => Self::Inferred,
        }
    }
}

/// A file that can be compiled on its own. Mirrors [`EntryPoint`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct EntryPointDto {
    /// Its path, relative to the project root when it is under it, absolute otherwise.
    pub path: String,
    /// Its display name.
    pub name: String,
    /// Where it came from.
    pub origin: EntryPointOriginDto,
    /// Its rank among entry points; lower is more prominent.
    pub rank: u32,
    /// Whether this is [`Project::default_entry_point`].
    pub default: bool,
}

/// Read-only VCS status. Mirrors [`VcsStatus`]/[`RepositoryStatus`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct VcsSummaryDto {
    /// Whether a usable repository was found.
    pub available: bool,
    /// Why not, when it was not.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub reason: Option<String>,
    /// The current branch, on a usable repository.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub branch: Option<String>,
    /// `HEAD`'s short id.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub head: Option<String>,
    /// Whether the working tree has changes.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub dirty: Option<bool>,
}

impl From<&VcsStatus> for VcsSummaryDto {
    fn from(status: &VcsStatus) -> Self {
        match status {
            VcsStatus::Unavailable { reason } => Self {
                available: false,
                reason: Some(reason.clone()),
                branch: None,
                head: None,
                dirty: None,
            },
            VcsStatus::Repository(RepositoryStatus {
                branch,
                head_short_id,
                dirty,
                ..
            }) => Self {
                available: true,
                reason: None,
                branch: branch.clone(),
                head: head_short_id.clone(),
                dirty: Some(*dirty),
            },
        }
    }
}

/// A project's identity, entry points and VCS status. Mirrors [`Project`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProjectSummaryDto {
    /// The project root, absolute.
    pub root: String,
    /// `project.name`.
    pub name: String,
    /// Whether `lilyforge.toml` existed.
    pub manifest_origin: ManifestOriginDto,
    /// The output directory, absolute.
    pub output_dir: String,
    /// Every entry point, manifest-declared ones first, then inferred ones by rank.
    pub entry_points: Vec<EntryPointDto>,
    /// Read-only VCS status.
    pub vcs: VcsSummaryDto,
}

impl ProjectSummaryDto {
    /// Project a [`Project`] and its already-computed [`VcsStatus`] — VCS status is deliberately
    /// not recomputed here: it is lazy and cancellable (`lilyproject::vcs`'s own module
    /// documentation), and this crate does not own the decision of when to ask for it again.
    #[must_use]
    pub fn project(project: &Project, vcs: &VcsStatus) -> Self {
        let default_entry = project.default_entry_point().map(|entry| entry.file);
        Self {
            root: project.root().to_string(),
            name: project.manifest().name().to_owned(),
            manifest_origin: if project.manifest().is_synthetic() {
                ManifestOriginDto::Synthetic
            } else {
                ManifestOriginDto::Real
            },
            output_dir: project.output_dir().to_string(),
            entry_points: project
                .entry_points()
                .iter()
                .map(|entry| entry_point_dto(project, entry, default_entry))
                .collect(),
            vcs: VcsSummaryDto::from(vcs),
        }
    }
}

fn entry_point_dto(
    project: &Project,
    entry: &EntryPoint,
    default_entry: Option<lilyproject::model::ProjectFileId>,
) -> EntryPointDto {
    let path = project
        .index()
        .by_id(entry.file)
        .map_or_else(String::new, |file| {
            relative_or_absolute(project.root(), &file.path)
        });
    EntryPointDto {
        path,
        name: entry.name.clone(),
        origin: EntryPointOriginDto::from(entry.origin),
        rank: entry.rank,
        default: default_entry == Some(entry.file),
    }
}

/// `path`, relative to `root` when it is under it, absolute otherwise.
pub(crate) fn relative_or_absolute(root: &VfsPath, path: &VfsPath) -> String {
    Utf8Path::new(path.as_str())
        .strip_prefix(Utf8Path::new(root.as_str()))
        .map_or_else(|_| path.to_string(), ToString::to_string)
}

/// One `\include` that did not resolve. Mirrors [`UnresolvedInclude`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct UnresolvedIncludeDto {
    /// The including file, relative to the project root when it is under it.
    pub from: String,
    /// The spelling that did not resolve.
    pub spelling: String,
    /// Every directory that was searched, in LilyPond's own order.
    pub searched: Vec<String>,
}

/// What one [`IncludeNodeDto`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum IncludeNodeStatusDto {
    /// A file inside the project, expanded here.
    Resolved,
    /// Resolved into the LilyPond data tree rather than the project. Never expanded: the data
    /// tree is not the user's to navigate, and walking it would bury the project's own structure.
    System,
    /// The spelling resolved to nothing. `searched` says where LilyPond looked.
    Unresolved,
    /// This file is already an ancestor of itself here: the edge that closes a cycle. Not expanded
    /// — expanding it is what "cycle" means — and it is here so that a cycle is *visible* rather
    /// than merely survived.
    Cycle,
    /// Already expanded elsewhere in this tree. A diamond, not a cycle: two files including one
    /// third is ordinary and correct. Not expanded again, so the tree stays the size of the graph
    /// rather than of its path count.
    Repeated,
}

/// One node of the include tree: a file, and how the `\include` that reached it was written.
///
/// The tree is the *walk* of the include graph from one entry point, so the same file appears once
/// per include site that reaches it — which is what a navigation surface needs, since each of those
/// sites is a real place in a real file the user can jump to. Re-expansion is what is suppressed
/// (`Repeated`/`Cycle`), never the row itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct IncludeNodeDto {
    /// The included file, relative to the project root when it is under it. For an `unresolved`
    /// node this is the spelling itself: there is no file to name.
    pub path: String,
    /// The `\include "…"` spelling that reached this node, exactly as written. `None` at the root,
    /// which no `\include` reached.
    pub spelling: Option<String>,
    /// The file the `\include` is written in, relative to the project root. `None` at the root.
    pub from: Option<String>,
    /// Where the string literal is, in `from` — a real source span, so the row is a jump target
    /// and not only a label. `None` at the root.
    pub site: Option<RangeDto>,
    /// Whether the spelling was found beside a construct the scanner could not fully follow.
    pub confident: bool,
    /// What this node is.
    pub status: IncludeNodeStatusDto,
    /// Every directory searched, in LilyPond's own order. Non-empty only for `unresolved`.
    pub searched: Vec<String>,
    /// The includes written in this file, in source order. Always empty unless `status` is
    /// `resolved`.
    pub includes: Vec<IncludeNodeDto>,
}

/// An entry point's include structure: the transitive closure of [`CompilationUnit`], plus the
/// navigable tree the include navigator needs on top of it.
///
/// [`CompilationUnit`]: lilyproject::include::CompilationUnit
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct IncludeGraphDto {
    /// The entry point this unit was built from.
    pub entry: String,
    /// Every file in the unit, entry first, in deterministic order.
    pub files: Vec<String>,
    /// Every `\include` resolved into the LilyPond data tree.
    pub system_includes: Vec<String>,
    /// Every `\include` that did not resolve.
    pub unresolved: Vec<UnresolvedIncludeDto>,
    /// The walk of the graph from `entry`, one node per include site.
    pub tree: IncludeNodeDto,
    /// Every detected cycle, as the files it runs through in walk order — the whole-project
    /// answer, which the tree's own `cycle` nodes show one closing edge of each.
    pub cycles: Vec<Vec<String>>,
}

impl IncludeGraphDto {
    /// Project the compilation unit rooted at `entry`, or `None` if `entry` is not a file
    /// `project` knows about — matching [`Project::compilation_unit`]'s own contract.
    #[must_use]
    pub fn project(project: &Project, entry: lilyproject::model::ProjectFileId) -> Option<Self> {
        let unit = project.compilation_unit(entry)?;
        let path_of = |id: lilyproject::model::ProjectFileId| {
            project.index().by_id(id).map_or_else(String::new, |file| {
                relative_or_absolute(project.root(), &file.path)
            })
        };

        let mut expanded = HashSet::new();
        let tree = include_node(project, unit.entry, None, &mut Vec::new(), &mut expanded);

        Some(Self {
            entry: path_of(unit.entry),
            files: unit.files.into_iter().map(path_of).collect(),
            system_includes: unit
                .system_includes
                .iter()
                .map(VfsPath::to_string)
                .collect(),
            unresolved: unit
                .unresolved
                .iter()
                .map(|unresolved| unresolved_dto(project, unresolved))
                .collect(),
            tree,
            cycles: project
                .index()
                .include_graph()
                .cycles()
                .iter()
                .map(|cycle| cycle.files.iter().copied().map(path_of).collect())
                .collect(),
        })
    }
}

/// One node of the walk, and everything below it.
///
/// `ancestors` is the current path from the root, which is what distinguishes a cycle (the file is
/// on it) from a diamond (the file was merely expanded somewhere else); `expanded` is every file
/// already expanded anywhere in this tree. Both are needed: a cycle is a defect worth showing as
/// one, a diamond is not.
fn include_node(
    project: &Project,
    file: lilyproject::model::ProjectFileId,
    edge: Option<&IncludeEdge>,
    ancestors: &mut Vec<lilyproject::model::ProjectFileId>,
    expanded: &mut HashSet<lilyproject::model::ProjectFileId>,
) -> IncludeNodeDto {
    let path = project.index().by_id(file).map_or_else(String::new, |it| {
        relative_or_absolute(project.root(), &it.path)
    });
    let from = edge.map(|edge| {
        project
            .index()
            .by_id(edge.from)
            .map_or_else(String::new, |it| {
                relative_or_absolute(project.root(), &it.path)
            })
    });
    let mut node = IncludeNodeDto {
        path,
        spelling: edge.map(|edge| edge.site.spelling.clone()),
        from,
        site: edge.and_then(|edge| site_range(project, edge.from, edge.site.span.range)),
        confident: edge.is_none_or(|edge| edge.site.confident),
        status: IncludeNodeStatusDto::Resolved,
        searched: Vec::new(),
        includes: Vec::new(),
    };

    if ancestors.contains(&file) {
        node.status = IncludeNodeStatusDto::Cycle;
        return node;
    }
    if !expanded.insert(file) {
        node.status = IncludeNodeStatusDto::Repeated;
        return node;
    }

    ancestors.push(file);
    let graph = project.index().include_graph();
    for edge in graph.includes_of(file) {
        node.includes.push(include_node(
            project,
            edge.to,
            Some(edge),
            ancestors,
            expanded,
        ));
    }
    // A file's system and unresolved includes are its own rows too: the design asks for unresolved
    // includes to be *visible in the tree*, and a flat list beside it is not where the user is
    // looking when they are following the structure of one file.
    for system in graph.system_includes().iter().filter(|it| it.from == file) {
        node.includes.push(IncludeNodeDto {
            path: system.path.to_string(),
            spelling: Some(system.site.spelling.clone()),
            from: Some(node.path.clone()),
            site: site_range(project, file, system.site.span.range),
            confident: system.site.confident,
            status: IncludeNodeStatusDto::System,
            searched: Vec::new(),
            includes: Vec::new(),
        });
    }
    for unresolved in graph.unresolved().iter().filter(|it| it.from == file) {
        node.includes.push(IncludeNodeDto {
            path: unresolved.site.spelling.clone(),
            spelling: Some(unresolved.site.spelling.clone()),
            from: Some(node.path.clone()),
            site: site_range(project, file, unresolved.site.span.range),
            confident: unresolved.site.confident,
            status: IncludeNodeStatusDto::Unresolved,
            searched: unresolved.searched.iter().map(VfsPath::to_string).collect(),
            includes: Vec::new(),
        });
    }
    ancestors.pop();
    node
}

/// The line/character range of an include site inside `file`, read from disk the same way
/// [`crate::dto::diagnostic::resolve_range`] does and for the same reason: neither this crate nor
/// `lilyproject` keeps a line index around once scanning is done.
fn site_range(
    project: &Project,
    file: lilyproject::model::ProjectFileId,
    range: lilycore::span::TextRange,
) -> Option<RangeDto> {
    let path = &project.index().by_id(file)?.path;
    let bytes = std::fs::read(path.as_std_path()).ok()?;
    let text = Text::from_bytes(&bytes, path.as_utf8_path()).ok()?;
    let index = text.line_index();
    let start = index.offset_to_line_col(range.start(), PositionEncoding::Utf16)?;
    let end = index.offset_to_line_col(range.end(), PositionEncoding::Utf16)?;
    Some(RangeDto {
        start: PositionDto {
            line: start.line,
            character: start.col,
        },
        end: PositionDto {
            line: end.line,
            character: end.col,
        },
    })
}

/// A file's primary classification. Mirrors [`FileRole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum FileRoleDto {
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

impl From<FileRole> for FileRoleDto {
    fn from(role: FileRole) -> Self {
        match role {
            FileRole::Score => Self::Score,
            FileRole::Included => Self::Included,
            FileRole::Standalone => Self::Standalone,
            FileRole::Output => Self::Output,
            FileRole::Asset => Self::Asset,
            FileRole::Excluded => Self::Excluded,
        }
    }
}

/// One file's VCS status. Mirrors [`FileStatus`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum VcsFileStatusDto {
    /// Not tracked by git at all.
    Untracked,
    /// Tracked, and its content differs from the index.
    Modified,
    /// Staged for the next commit.
    Staged,
    /// Tracked and unchanged.
    Clean,
    /// Matched by an exclude rule.
    Ignored,
    /// In a conflicted merge state.
    Conflicted,
}

impl From<FileStatus> for VcsFileStatusDto {
    fn from(status: FileStatus) -> Self {
        match status {
            FileStatus::Untracked => Self::Untracked,
            FileStatus::Modified => Self::Modified,
            FileStatus::Staged => Self::Staged,
            FileStatus::Clean => Self::Clean,
            FileStatus::Ignored => Self::Ignored,
            FileStatus::Conflicted => Self::Conflicted,
        }
    }
}

/// One file inside a project's index. Mirrors [`ProjectFile`], adding nothing the domain model does
/// not already compute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ProjectFileDto {
    /// Its path, relative to the project root when it is under it, absolute otherwise — the same
    /// convention [`EntryPointDto::path`] uses.
    pub path: String,
    /// Its primary classification.
    pub role: FileRoleDto,
    /// Whether the manifest declares it, or entry-point inference selected it.
    pub is_entry_point: bool,
    /// Whether some other file in the project `\include`s it.
    pub is_included: bool,
    /// Its VCS status, when the project is inside a usable repository and git reported anything
    /// other than [`FileStatus::Clean`] for it. `None` both when there is no repository and when
    /// the file is clean — [`RepositoryStatus::files`]'s own "only the interesting ones" contract.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub vcs_status: Option<VcsFileStatusDto>,
}

/// A project's full file list, flat: the Project Explorer's own virtualised tree primitive builds
/// hierarchy from `path`, so this DTO does not nest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FileTreeDto {
    /// The project root, absolute — matches [`ProjectSummaryDto::root`].
    pub root: String,
    /// Every file in the project's index, in the index's own order.
    pub files: Vec<ProjectFileDto>,
}

impl FileTreeDto {
    /// Project `project`'s index and its already-computed [`VcsStatus`] — like
    /// [`ProjectSummaryDto::project`], VCS status is deliberately not recomputed here.
    #[must_use]
    pub fn project(project: &Project, vcs: &VcsStatus) -> Self {
        let vcs_by_path = vcs_status_by_absolute_path(vcs);
        Self {
            root: project.root().to_string(),
            files: project
                .index()
                .files()
                .map(|file| project_file_dto(project, file, &vcs_by_path))
                .collect(),
        }
    }
}

/// Project one file. `pub(crate)`, not private: `crate::handlers`' incremental
/// `project/file-changed` event projects a single changed [`ProjectFile`] the same way
/// [`FileTreeDto::project`] projects every file, and should not duplicate this mapping to do it.
pub(crate) fn project_file_dto(
    project: &Project,
    file: &ProjectFile,
    vcs_by_path: &std::collections::HashMap<String, VcsFileStatusDto>,
) -> ProjectFileDto {
    ProjectFileDto {
        path: relative_or_absolute(project.root(), &file.path),
        role: FileRoleDto::from(file.role),
        is_entry_point: file.is_entry_point,
        is_included: file.is_included,
        vcs_status: vcs_by_path.get(file.path.as_str()).copied(),
    }
}

/// Every non-clean file [`VcsStatus`] reports, keyed by absolute path.
/// [`RepositoryStatus::files`] is relative to `repo_root`, which may be an ancestor of the
/// project root (the project can be a subdirectory of a larger repository), so the join has to
/// happen here rather than by comparing strings directly against [`ProjectFile::path`].
pub(crate) fn vcs_status_by_absolute_path(
    vcs: &VcsStatus,
) -> std::collections::HashMap<String, VcsFileStatusDto> {
    let VcsStatus::Repository(RepositoryStatus {
        repo_root, files, ..
    }) = vcs
    else {
        return std::collections::HashMap::new();
    };
    files
        .iter()
        .filter_map(|(relative, status)| {
            let absolute = repo_root.join(relative).ok()?;
            Some((absolute.to_string(), VcsFileStatusDto::from(*status)))
        })
        .collect()
}

/// The payload of the `project/file-changed` event: one debounced batch of disk changes for the
/// currently open project, published by the background file watcher, never by polling. Deliberately
/// does not distinguish "a file open in an editor tab changed" from "the tree changed" — the
/// frontend already knows which paths it has open and correlates that itself; the backend's only
/// job is reporting disk truth. A change this process caused with `project/save-file` and that read
/// back identically is suppressed before publication (the self-echo check) and never appears here
/// at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FileChangeEventDto {
    /// The project root this batch belongs to.
    pub root: String,
    /// Files created or modified, already re-classified against the current index.
    pub changed: Vec<ProjectFileDto>,
    /// Files removed, by path (same convention as [`ProjectFileDto::path`]).
    pub removed: Vec<String>,
}

/// The result of `project/restore-session`: the most recently opened project, if there is one and
/// it still opens cleanly, plus its persisted panel layout.
///
/// `layout` mirrors [`lilyproject::session::SessionState::layout`] verbatim: an opaque JSON value
/// this crate — like `lilyproject` itself — never interprets. `apps/lilyforge`'s own `LayoutState`
/// type owns its shape entirely: the panel layout is the shell's, and this crate does not invent a
/// second slot for it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RestoreSessionDto {
    /// The most recently opened project, or `None` when there is not one, or the one recorded no
    /// longer opens (its directory was moved or deleted, say — degrading to a fresh default is
    /// this method's own contract, matching [`lilyproject::session::SessionState::load`]'s
    /// existing corrupt-file policy applied to the same failure at the whole-project scale).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub project: Option<ProjectSummaryDto>,
    /// That project's persisted panel layout, or `null` if there is no project or it has never
    /// been saved.
    #[serde(skip_serializing_if = "serde_json::Value::is_null", default)]
    pub layout: serde_json::Value,
}

/// Parameters for `project/save-session`: the panel layout to persist for whichever project
/// [`RestoreSessionDto`] most recently reported. A no-op, successfully, when no project has been
/// restored this session yet — matching [`RestoreSessionDto::project`]'s own "an absence is data,
/// not an error" policy: there is nowhere to persist to, which is a fact the caller can act on, not
/// a broken request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SaveSessionParamsDto {
    /// Opaque to this crate, exactly as [`RestoreSessionDto::layout`] is.
    #[serde(default)]
    pub layout: serde_json::Value,
}

/// Parameters for `project/open`: a path the user picked through the native file/folder dialog.
/// `path` may name either a project directory or a standalone `.ly` file — see
/// [`OpenProjectResultDto::active_file`] for how the latter is resolved; this crate never opens a
/// bare file as a project root itself (`lilyproject::model::Project::open` requires a directory),
/// so a file path's *parent* directory becomes the opened project, exactly as if the user had
/// opened that folder and then clicked the file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OpenProjectParamsDto {
    /// An absolute path to a project directory or a standalone `.ly` file within one, exactly as
    /// returned by the native dialog.
    pub path: String,
}

/// The result of `project/open`: unlike [`RestoreSessionDto`], `project` is never `None` — a path
/// that does not open is reported as a real [`crate::envelope::BridgeError`], since the user
/// explicitly chose it a moment ago (EH-5's "partial results beat no results" applies to *silent*
/// restoration; an explicit user action that fails gets a real, actionable error instead).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct OpenProjectResultDto {
    /// The newly opened project.
    pub project: ProjectSummaryDto,
    /// That project's persisted panel layout, exactly as [`RestoreSessionDto::layout`].
    #[serde(skip_serializing_if = "serde_json::Value::is_null", default)]
    pub layout: serde_json::Value,
    /// When [`OpenProjectParamsDto::path`] named a standalone file rather than a directory: that
    /// file's path, relative to [`OpenProjectResultDto::project`]'s root, so the frontend can open
    /// it as the initial active tab — a presentation decision, not one this crate makes on the
    /// frontend's behalf.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub active_file: Option<String>,
}

/// One entry in `project/recent`'s response. Mirrors [`lilyproject::session::RecentProject`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecentProjectDto {
    /// The project's root, absolute.
    pub root: String,
    /// When it was last opened, as Unix milliseconds.
    pub last_opened_unix_ms: u64,
}

/// The result of `project/recent`: every project `RecentProjects::record` has ever recorded and
/// whose directory still exists, most recently opened first — the `Open Recent` command's data
/// source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct RecentProjectsDto {
    /// Most recently opened first.
    pub entries: Vec<RecentProjectDto>,
}

/// A document's line ending. Mirrors [`LineEnding`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum LineEndingDto {
    /// `\n`.
    Lf,
    /// `\r\n`.
    CrLf,
    /// `\r`.
    Cr,
}

impl From<LineEndingDto> for LineEnding {
    fn from(dto: LineEndingDto) -> Self {
        match dto {
            LineEndingDto::Lf => Self::Lf,
            LineEndingDto::CrLf => Self::CrLf,
            LineEndingDto::Cr => Self::Cr,
        }
    }
}

impl From<LineEnding> for LineEndingDto {
    fn from(ending: LineEnding) -> Self {
        match ending {
            LineEnding::Lf => Self::Lf,
            LineEnding::CrLf => Self::CrLf,
            LineEnding::Cr => Self::Cr,
        }
    }
}

/// Parameters for `project/save-file`. `path` is relative to the open project's root, the same
/// convention [`ProjectFileDto::path`] reports it in. `content` is the buffer's exact current text
/// — the editor's own `did_change` stream already keeps `lilyls`'s analysis in sync, so this is a
/// second, explicit channel for "write this to disk now," not a duplicate of the first.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct SaveFileParamsDto {
    /// The file to write, relative to the project root.
    pub path: String,
    /// Its exact content.
    pub content: String,
    /// The line ending to normalise every terminator to on write (`lilycore::text::
    /// convert_line_endings`) — never the frontend splitting and rejoining lines itself.
    pub line_ending: LineEndingDto,
    /// Monaco generation durably saved. Present desktop clients use it to retire the matching
    /// recovery entry without allowing a late debounce to recreate it; absent for older clients.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_generation: Option<u64>,
    /// Explicit BOM preference; older clients preserve the existing file's BOM.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub has_bom: Option<bool>,
    /// Reject a queued save if a different project has since been opened.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_root: Option<String>,
}

/// Parameters for `project/create-file`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CreateFileParamsDto {
    /// The path to create, relative to the project root.
    pub path: String,
    /// `true` to create an empty directory; `false` for an empty file.
    #[serde(default)]
    pub directory: bool,
}

/// Parameters for `project/delete-file`. Deletes a directory and everything under it, or a single
/// file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct DeleteFileParamsDto {
    /// The path to delete, relative to the project root.
    pub path: String,
}

/// Parameters for `project/rename-file` and `project/move-file` — the same operation, a filesystem
/// rename, under the two names the Project Explorer's UI distinguishes (renaming in place versus
/// dragging to a new location).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct MoveFileParamsDto {
    /// The current path, relative to the project root.
    pub from: String,
    /// The new path, relative to the project root.
    pub to: String,
}

/// Parameters for `project/read-file`: opening a file in the editor needs its content from
/// somewhere that is not the frontend reading disk itself (`docs/CONVENTIONS.md` §2 — every backend
/// read crosses through the generated bridge client).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ReadFileParamsDto {
    /// The file to read, relative to the project root.
    pub path: String,
}

/// The result of `project/read-file`: a file's content plus the two facts the status bar's encoding
/// and line-ending indicators need, both detected by `lilycore::text::Text` from the raw bytes
/// rather than assumed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ReadFileResultDto {
    /// The file's content, decoded as UTF-8, with any byte-order mark already stripped (see
    /// `has_bom`) — exactly what `Text::from_bytes` reports it as, never re-decoded here.
    pub content: String,
    /// The line ending `lilycore::text::Text::dominant_line_ending` detected — mixed documents
    /// report their dominant ending; the frontend does not need to know they were mixed to open
    /// one, only what to default a fresh save to.
    pub line_ending: LineEndingDto,
    /// Whether the file had a UTF-8 byte order mark.
    pub has_bom: bool,
}

fn unresolved_dto(project: &Project, unresolved: &UnresolvedInclude) -> UnresolvedIncludeDto {
    UnresolvedIncludeDto {
        from: project
            .index()
            .by_id(unresolved.from)
            .map_or_else(String::new, |file| {
                relative_or_absolute(project.root(), &file.path)
            }),
        spelling: unresolved.site.spelling.clone(),
        searched: unresolved.searched.iter().map(VfsPath::to_string).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// The new-project wizard, driving `lilyproject`'s real
// `templates()`/`instantiate()` directly — the wizard's form fields are exactly
// `TemplateVarsDto`'s fields, no more, no fewer, so the UI cannot silently support a template
// variable `lilyproject` does not.
// ---------------------------------------------------------------------------------------------

/// Mirrors [`lilyproject::template::Template`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TemplateDto {
    /// [`lilyproject::template::Template::id`].
    pub id: String,
    /// [`lilyproject::template::Template::name`].
    pub name: String,
    /// [`lilyproject::template::Template::description`].
    pub description: String,
}

impl From<&lilyproject::template::Template> for TemplateDto {
    fn from(template: &lilyproject::template::Template) -> Self {
        Self {
            id: template.id.to_owned(),
            name: template.name.to_owned(),
            description: template.description.to_owned(),
        }
    }
}

/// `project/templates`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ListTemplatesResultDto {
    /// Every template [`lilyproject::template::templates`] returns, in that function's own order.
    pub templates: Vec<TemplateDto>,
}

/// Mirrors [`lilyproject::template::TemplateVars`] exactly — every field, no more, no fewer, per
/// this module's own doc.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct TemplateVarsDto {
    /// `{{title}}`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub title: Option<String>,
    /// `{{composer}}`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub composer: Option<String>,
    /// `{{instrument}}` — only the `solo` template uses this one.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub instrument: Option<String>,
}

impl From<&TemplateVarsDto> for lilyproject::template::TemplateVars {
    fn from(dto: &TemplateVarsDto) -> Self {
        Self {
            title: dto.title.clone(),
            composer: dto.composer.clone(),
            instrument: dto.instrument.clone(),
        }
    }
}

/// `project/create-from-template`'s parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CreateFromTemplateParamsDto {
    /// [`TemplateDto::id`] to instantiate.
    pub id: String,
    /// Where to instantiate it, absolute. Must not already exist as a non-empty directory —
    /// [`lilyproject::template::instantiate`]'s own refusal, surfaced as a real
    /// [`crate::envelope::BridgeError`], never silently merged into existing files.
    pub into: String,
    /// The substitution variables.
    pub vars: TemplateVarsDto,
}

/// `project/create-from-template`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct CreateFromTemplateResultDto {
    /// Every file [`lilyproject::template::instantiate`] wrote, absolute.
    pub files: Vec<String>,
}

/// One text replacement within a file, in the same UTF-16 `range`/`new-text` shape LSP's own
/// `TextEdit` uses (`crate::dto::diagnostic::RangeDto` — Monaco's own convention, matching every
/// other cross-boundary range in this crate).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct WorkspaceTextEditDto {
    /// The range being replaced.
    pub range: RangeDto,
    /// The text to put in its place — empty for a pure deletion.
    pub new_text: String,
}

/// Every edit for one file — a multi-file replace is applied as one `WorkspaceEdit`-shaped
/// operation, mirroring `lsp_types::WorkspaceEdit`'s own per-file grouping without depending on
/// `lsp_types` itself (`apps/lilyforge/src-tauri` reaches `lsp_types` only through the separate
/// `ls` domain, never through `lilybridge`'s own DTOs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct FileEditDto {
    /// Revision of the complete text searched. Missing or stale bases are refused on apply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_revision: Option<String>,
    /// The file being edited, as a `file://` URI.
    pub uri: String,
    /// Every edit to apply to it, in any order — `handlers::handle_replace_in_files` applies them
    /// from the end of the file backwards, so the caller need not pre-sort them itself to keep
    /// earlier ranges from shifting under later ones.
    pub edits: Vec<WorkspaceTextEditDto>,
}

/// `project/replace-in-files`'s parameters: one atomic multi-file edit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ReplaceInFilesParamsDto {
    /// Every file's own edits.
    pub edits: Vec<FileEditDto>,
}

/// `project/replace-in-files`'s response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct ReplaceInFilesResultDto {
    /// Every file actually written, as `file://` URIs, in the same order `params.edits` named
    /// them. Empty, with every file left untouched, if any one edit could not be applied (an
    /// out-of-range position, an unreadable file) — see
    /// `handlers::handle_replace_in_files`'s own doc for why this is all-or-nothing.
    pub files_changed: Vec<String>,
}

/// `project/undo-replace`'s response — no parameters: there is exactly one pending replace to undo,
/// the most recent [`ReplaceInFilesParamsDto`] this session applied, never a deeper history
/// (reversible in a single action, not arbitrarily reversible).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub struct UndoReplaceResultDto {
    /// Every file restored to its pre-replace content, as `file://` URIs. Empty if there was
    /// nothing pending to undo (already undone, or nothing has been replaced this session).
    pub files_restored: Vec<String>,
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::Vfs;
    use lilyproject::model::OpenOptions;

    use super::*;

    #[test]
    fn a_synthetic_manifest_reports_as_such() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(
            VfsPath::new("/proj/score.ly").unwrap(),
            "\\version \"2.24.0\"\n",
        );
        let token = CancellationToken::new();
        let root = VfsPath::new("/proj").unwrap();
        let (project, _diagnostics) =
            Project::open(&root, &mut vfs, &OpenOptions::default(), &token).unwrap();

        let vcs = VcsStatus::Unavailable {
            reason: "no repository".to_owned(),
        };
        let dto = ProjectSummaryDto::project(&project, &vcs);
        assert_eq!(dto.manifest_origin, ManifestOriginDto::Synthetic);
        assert!(!dto.vcs.available);
        assert_eq!(dto.vcs.reason.as_deref(), Some("no repository"));
    }

    #[test]
    fn an_unavailable_vcs_status_has_no_branch_or_dirty_flag() {
        let dto = VcsSummaryDto::from(&VcsStatus::Unavailable {
            reason: "not a git repository".to_owned(),
        });
        assert!(!dto.available);
        assert!(dto.branch.is_none());
        assert!(dto.dirty.is_none());
    }

    #[test]
    fn a_file_tree_projects_every_indexed_file_with_no_vcs_repository() {
        let (mut vfs, fs) = Vfs::in_memory();
        fs.insert_str(
            VfsPath::new("/proj/score.ly").unwrap(),
            "\\version \"2.24.0\"\n\\include \"parts.ily\"\n",
        );
        fs.insert_str(VfsPath::new("/proj/parts.ily").unwrap(), "");
        let token = CancellationToken::new();
        let root = VfsPath::new("/proj").unwrap();
        let opts = OpenOptions {
            scan_content: true,
            ..OpenOptions::default()
        };
        let (project, _diagnostics) = Project::open(&root, &mut vfs, &opts, &token).unwrap();

        let vcs = VcsStatus::Unavailable {
            reason: "no repository".to_owned(),
        };
        let dto = FileTreeDto::project(&project, &vcs);
        assert_eq!(dto.root, "/proj");
        assert_eq!(dto.files.len(), 2);
        assert!(dto.files.iter().all(|file| file.vcs_status.is_none()));

        let score = dto.files.iter().find(|f| f.path == "score.ly").unwrap();
        assert!(score.is_entry_point);
        assert!(!score.is_included);

        let parts = dto.files.iter().find(|f| f.path == "parts.ily").unwrap();
        assert_eq!(parts.role, FileRoleDto::Included);
        assert!(parts.is_included);
    }

    #[test]
    fn vcs_status_is_matched_by_absolute_path_even_when_the_repo_root_is_an_ancestor() {
        let vcs = VcsStatus::Repository(RepositoryStatus {
            repo_root: VfsPath::new("/repo").unwrap(),
            branch: Some("main".to_owned()),
            head_short_id: Some("abc123".to_owned()),
            dirty: true,
            files: vec![(
                camino::Utf8PathBuf::from("proj/score.ly"),
                FileStatus::Modified,
            )],
        });
        let by_path = vcs_status_by_absolute_path(&vcs);
        assert_eq!(
            by_path.get("/repo/proj/score.ly").copied(),
            Some(VcsFileStatusDto::Modified)
        );
    }
}
