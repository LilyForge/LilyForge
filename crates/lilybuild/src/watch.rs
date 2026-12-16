// SPDX-License-Identifier: MIT OR Apache-2.0

//! Watch mode — turning filesystem changes into scheduled rebuilds.
//!
//! # Why `Arc<TokioMutex<Project>>`, and a profile parameter
//!
//! Not
//! `watch(project: Arc<Project>, scheduler: Arc<Scheduler>, token: CancellationToken) -> impl Stream<...>`:
//! applying a batch of filesystem events needs [`lilyproject::index::ProjectIndex::apply`], which
//! takes `&mut ProjectIndex` and `&mut Vfs` — a plain `Arc<Project>` grants neither, and this
//! function runs for as long as the caller keeps watching, concurrently with whatever else the
//! caller does with the same project (an IDE reads `Project` from its own UI thread while a save is
//! mid-debounce here). `Arc<tokio::sync::Mutex<Project>>` is the smallest change that makes both
//! true at once — shared, mutable, safe to hold across the `.await` points `ProjectIndex::apply`
//! and `Scheduler::request` both have.
//!
//! Which [`BuildProfile`] a watch-triggered rebuild uses is a choice too. [`WatchOptions::profile`]
//! answers that explicitly rather than leaving it a hidden default no caller can see: `preview` is
//! the profile intended to run on every save, so it is this module's default, and a caller wanting
//! a full build on every change may ask for one instead.

use std::collections::HashSet;
use std::sync::Arc;

use lilycore::cancel::CancellationToken;
use lilycore::vfs::{CaseSensitivity, FileWatcher, OsFileSystem, Vfs, WatcherConfig};
use lilyproject::index::IndexDelta;
use lilyproject::model::{EntryPoint, Project, ProjectFileId};
use tokio::sync::Mutex as TokioMutex;
use tokio_stream::wrappers::ReceiverStream;
use tokio_stream::Stream;

use crate::cache::CachedOutcome;
use crate::error::Result;
use crate::request::{BuildProfile, BuildRequest};
use crate::scheduler::{BuildSinks, Priority, Scheduler};

/// Tuning for one [`watch`] call.
///
/// Carries a concrete [`lilytool::Toolchain`] rather than a [`lilytool::ToolchainRegistry`] to
/// resolve one from: `watch` runs for the lifetime of a session and must not re-resolve a
/// toolchain — a real filesystem probe — on every affected file in every burst. The caller
/// resolves one once (exactly as `apps/lilyforge-cli`'s `build` already does for a single build)
/// and hands it here.
#[derive(Debug, Clone)]
pub struct WatchOptions {
    /// The toolchain every watch-triggered rebuild uses.
    pub toolchain: lilytool::Toolchain,
    /// The profile every watch-triggered rebuild uses. Default: [`BuildProfile::preview`].
    pub profile: BuildProfile,
    /// How the underlying [`FileWatcher`] debounces raw filesystem events, before this module's
    /// own fan-out logic ever runs. Default: [`WatcherConfig::default`].
    pub watcher: WatcherConfig,
    /// The trust policy's permission for every rebuild. `None`, the default, rebuilds nothing:
    /// each one is refused.
    pub approval: Option<crate::trust::Approval>,
}

impl WatchOptions {
    /// Watch with `toolchain`, the [`BuildProfile::preview`] profile, and the default watcher
    /// tuning.
    #[must_use]
    pub fn new(toolchain: lilytool::Toolchain) -> Self {
        Self {
            toolchain,
            profile: BuildProfile::preview(),
            watcher: WatcherConfig::default(),
            approval: None,
        }
    }
}

/// Watch `project` and enqueue a [`crate::scheduler::Priority::WatchTriggered`] rebuild, through
/// `scheduler`, for every entry point a change affects.
///
/// This crate never starts itself unasked: nothing calls this function except a caller that has
/// already decided watching should happen — off by default in the CLI, on by default in the IDE's
/// own usage of this crate. Stopping is `token.cancel()`; the returned stream ends shortly
/// afterward (bounded by [`FileWatcher::CANCEL_POLL`]), and any watch-triggered build still running
/// is cancelled, exactly as [`Scheduler::request`] already cancels a superseded build — a
/// user-initiated build in flight for the same target is *not* touched by stopping the watch, the
/// same priority distinction the scheduler already draws.
///
/// # Errors in the stream, not from this function
///
/// This function itself cannot fail — starting the underlying `FileWatcher` can, and a failure
/// there (a watch event storm and its kind are typed outcomes, never a panic) ends the stream
/// immediately after logging at `warn`, rather than this function returning a `Result` a caller
/// would have to unwrap before it could even begin iterating.
pub fn watch(
    project: Arc<TokioMutex<Project>>,
    scheduler: Arc<Scheduler>,
    options: WatchOptions,
    token: CancellationToken,
) -> impl Stream<Item = (EntryPoint, Result<CachedOutcome>)> {
    let (sender, receiver) = tokio::sync::mpsc::channel(64);

    tokio::spawn(async move {
        let root = project.lock().await.root().clone();

        let mut watcher = match FileWatcher::new(&options.watcher, token.clone()) {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(%error, "cannot start the filesystem watcher; watch mode is unavailable");
                return;
            }
        };
        if let Err(error) = watcher.watch(&root) {
            tracing::warn!(%error, directory = %root, "cannot watch the project root");
            return;
        }

        let mut events = watcher.into_async_receiver(64);
        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );

        while let Some(batch) = events.recv().await {
            if token.is_cancelled() {
                break;
            }

            let delta = {
                let mut guard = project.lock().await;
                match guard.apply_events(&mut vfs, &batch.events, &token) {
                    Ok(delta) => delta,
                    Err(error) => {
                        tracing::warn!(%error, "cannot apply a watch event batch; skipping it");
                        continue;
                    }
                }
            };

            let targets = {
                let guard = project.lock().await;
                affected_entry_points(&guard, &delta)
            };

            for target in targets {
                let (entry_point, request) = {
                    let guard = project.lock().await;
                    let Some(entry_point) = guard
                        .entry_points()
                        .iter()
                        .find(|entry| entry.file == target)
                        .cloned()
                    else {
                        continue;
                    };
                    let Some(request) = build_request(
                        &guard,
                        target,
                        &options.profile,
                        &options.toolchain,
                        options.approval,
                    ) else {
                        continue;
                    };
                    (entry_point, request)
                };

                let scheduler = Arc::clone(&scheduler);
                let sender = sender.clone();
                let token = token.clone();
                tokio::spawn(async move {
                    if token.is_cancelled() {
                        return;
                    }
                    let outcome = scheduler
                        .request(request, Priority::WatchTriggered, BuildSinks::default())
                        .await;
                    let _ = sender.send((entry_point, outcome)).await;
                });
            }
        }
    });

    ReceiverStream::new(receiver)
}

/// Every entry point whose compilation unit contains a file this delta touched, computed through
/// [`lilyproject::include::IncludeGraph::included_by`]'s transitive closure — not delegated to
/// [`IndexDelta`], which only names entry points affected by an *include-set* change (see this
/// module's own documentation).
fn affected_entry_points(project: &Project, delta: &IndexDelta) -> Vec<ProjectFileId> {
    let mut changed: Vec<ProjectFileId> = Vec::new();
    changed.extend(&delta.added);
    changed.extend(&delta.changed);
    changed.extend(&delta.removed);
    changed.extend(&delta.affected_entry_points);

    let graph = project.index().include_graph();
    let mut seen: HashSet<ProjectFileId> = HashSet::new();
    let mut ancestors: HashSet<ProjectFileId> = HashSet::new();
    let mut stack = changed;

    while let Some(id) = stack.pop() {
        if !seen.insert(id) {
            continue;
        }
        ancestors.insert(id);
        for edge in graph.included_by(id) {
            stack.push(edge.from);
        }
    }

    project
        .entry_points()
        .iter()
        .map(|entry| entry.file)
        .filter(|file| ancestors.contains(file))
        .collect()
}

/// Build a [`BuildRequest`] for `entry`, resolved against `project`'s current index and
/// `toolchain`. `None` if `entry` is no longer in the project — removed by the very event that
/// triggered this rebuild, or one of its included files no longer resolves to a known path.
fn build_request(
    project: &Project,
    entry: ProjectFileId,
    profile: &BuildProfile,
    toolchain: &lilytool::Toolchain,
    approval: Option<crate::trust::Approval>,
) -> Option<BuildRequest> {
    let unit = project.compilation_unit(entry)?;
    let mut paths = std::collections::BTreeMap::new();
    for &file in &unit.files {
        let project_file = project.index().by_id(file)?;
        paths.insert(file, project_file.path.clone());
    }

    Some(BuildRequest {
        unit,
        paths,
        profile: profile.clone(),
        toolchain: toolchain.clone(),
        working_dir: project.root().clone(),
        output_dir: project.output_dir(),
        include_paths: project.include_paths(),
        timeout: None,
        approval,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use lilycore::vfs::{Vfs, VfsPath};
    use lilyproject::model::OpenOptions;

    use super::*;

    #[test]
    fn a_shared_include_fans_out_to_every_entry_point_that_uses_it() {
        let (mut vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        fs.insert_str(
            root.join("main.ly").unwrap(),
            "\\version \"2.26.0\"\n\\include \"shared.ily\"\n",
        );
        fs.insert_str(
            root.join("second.ly").unwrap(),
            "\\version \"2.26.0\"\n\\include \"shared.ily\"\n",
        );
        fs.insert_str(root.join("shared.ily").unwrap(), "{ c4 }\n");

        let (project, _diagnostics) = Project::open(
            &root,
            &mut vfs,
            &OpenOptions {
                scan_content: true,
                ..OpenOptions::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();

        let shared_id = project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with("shared.ily"))
            .unwrap()
            .id;

        let delta = IndexDelta {
            changed: vec![shared_id],
            ..IndexDelta::default()
        };

        let affected = affected_entry_points(&project, &delta);
        assert_eq!(
            affected.len(),
            2,
            "both entry points share the include: {affected:?}"
        );
    }

    #[test]
    fn a_change_to_a_file_not_included_anywhere_affects_nothing() {
        let (mut vfs, fs) = Vfs::in_memory();
        let root = VfsPath::new("/proj").unwrap();
        fs.insert_str(
            root.join("main.ly").unwrap(),
            "\\version \"2.26.0\"\n{ c4 }\n",
        );
        fs.insert_str(
            root.join("unrelated.ly").unwrap(),
            "\\version \"2.26.0\"\n{ d4 }\n",
        );

        let (project, _diagnostics) = Project::open(
            &root,
            &mut vfs,
            &OpenOptions {
                scan_content: true,
                ..OpenOptions::default()
            },
            &CancellationToken::new(),
        )
        .unwrap();

        let main_id = project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with("main.ly"))
            .unwrap()
            .id;
        let unrelated_id = project
            .index()
            .files()
            .find(|file| file.path.as_str().ends_with("unrelated.ly"))
            .unwrap()
            .id;

        let delta = IndexDelta {
            changed: vec![unrelated_id],
            ..IndexDelta::default()
        };
        let affected = affected_entry_points(&project, &delta);
        assert_eq!(affected, vec![unrelated_id]);
        assert!(!affected.contains(&main_id));
    }
}
