// SPDX-License-Identifier: MIT OR Apache-2.0

//! The preview strategy — a caller-visible choice between a fast preview build and a full one,
//! never a hidden heuristic.
//!
//! `lilyforge build --preview` and a plain `lilyforge build` are two different, equally first-class
//! requests; this module is what makes that a type a caller passes, `BuildTier`, rather than a
//! profile name a caller has to remember to spell correctly. It adds no new mechanism beyond
//! [`crate::scheduler::Scheduler`] — a preview build is exactly a normal [`BuildRequest`] whose
//! profile is [`BuildProfile::preview`], which the cache and the scheduler already treat like any
//! other target.

use crate::cache::CachedOutcome;
use crate::error::Result;
use crate::request::{BuildProfile, BuildRequest};
use crate::scheduler::{BuildSinks, Priority, Scheduler};

/// Which tier of build is being asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildTier {
    /// The fast path: [`BuildProfile::preview`] — SVG with point-and-click, cheap enough to run on
    /// every save.
    Preview,
    /// Whatever profile `req.profile` already names, run on explicit request (Build, or Export).
    Full,
}

/// Request a build at an explicit tier.
///
/// [`BuildTier::Preview`] replaces `req.profile` with [`BuildProfile::preview`] regardless of what
/// it was set to — the tier, not the caller's profile field, is the source of truth once a caller
/// has chosen it explicitly. [`BuildTier::Full`] forwards `req` unchanged: "full" means "whatever
/// profile was asked for", not one specific one.
///
/// This is the entire module: a thin, explicit dispatch onto [`Scheduler::request`], because the
/// point is the *choice* being visible, not a new build mechanism. Its own cache key is computed
/// and checked first, same as any other target — most keystroke-triggered previews during real
/// editing are cache hits on unrelated files and misses only on the one actually being edited,
/// which is why this tier is cheap enough to run on every save in the first place.
///
/// # Errors
///
/// Whatever [`Scheduler::request`] reports.
pub async fn build(
    scheduler: &Scheduler,
    mut req: BuildRequest,
    tier: BuildTier,
    priority: Priority,
    sink: BuildSinks,
) -> Result<CachedOutcome> {
    if tier == BuildTier::Preview {
        req.profile = BuildProfile::preview();
    }
    scheduler.request(req, priority, sink).await
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::BTreeMap;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use lilycore::cancel::CancellationToken;
    use lilycore::vfs::VfsPath;
    use lilyproject::include::CompilationUnit;
    use lilyproject::model::ProjectFileId;
    use lilytool::{DiscoverySource, LilyPondVersion, Toolchain};

    use super::*;
    use crate::cache::ArtifactStore;
    use crate::outcome::{BuildOutcome, BuildStatus, Invocation, RawLog};
    use crate::progress::ProgressSink;
    use crate::scheduler::{Runner, SchedulerOptions};

    #[derive(Debug, Default)]
    struct RecordingRunner {
        profiles_seen: std::sync::Mutex<Vec<String>>,
        calls: AtomicU32,
    }

    impl Runner for RecordingRunner {
        fn run<'a>(
            &'a self,
            req: &'a BuildRequest,
            _token: &'a CancellationToken,
            _progress: Arc<dyn ProgressSink>,
            _log: Arc<dyn crate::process::LogSink>,
        ) -> Pin<Box<dyn Future<Output = Result<BuildOutcome>> + Send + 'a>> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.profiles_seen
                .lock()
                .unwrap()
                .push(req.profile.name().to_owned());
            Box::pin(async move {
                Ok(BuildOutcome {
                    status: BuildStatus::Succeeded,
                    exit_code: Some(0),
                    diagnostics: Vec::new(),
                    files: BTreeMap::new(),
                    artifacts: Vec::new(),
                    meta: crate::parse::BuildMeta {
                        failed_files: Vec::new(),
                        locale_understood: true,
                        lilypond_version: req.toolchain.version(),
                    },
                    phases: Vec::new(),
                    invocation: Invocation {
                        binary: req.toolchain.binary().clone(),
                        binary_version: req.toolchain.version(),
                        argv: Vec::new(),
                        cwd: req.working_dir.clone(),
                        env: Vec::new(),
                        locale: "C".to_owned(),
                        locale_confirmed: true,
                    },
                    log: RawLog::default(),
                })
            })
        }
    }

    fn request(dir: &std::path::Path) -> BuildRequest {
        let entry = ProjectFileId::from_raw(0);
        let score_path = dir.join("score.ly");
        std::fs::write(&score_path, "{ c4 }").unwrap();
        let mut paths = BTreeMap::new();
        paths.insert(
            entry,
            VfsPath::new(camino::Utf8Path::from_path(&score_path).unwrap()).unwrap(),
        );
        let output_dir = VfsPath::new(camino::Utf8Path::from_path(dir).unwrap()).unwrap();
        BuildRequest {
            unit: CompilationUnit {
                entry,
                files: vec![entry],
                system_includes: Vec::new(),
                unresolved: Vec::new(),
            },
            paths,
            profile: BuildProfile::check(),
            toolchain: Toolchain::from_parts(
                VfsPath::new(std::env::current_exe().unwrap().to_str().unwrap()).unwrap(),
                LilyPondVersion::new(2, 26, 0),
                VfsPath::new("/opt/lily/share/lilypond").unwrap(),
                lilytool::Capabilities::from_option_help(
                    "Options supported by `ly:set-option':\n  point-and-click (#t)  x\n  crop (#f)  x\n  preview (#f)  x\n  print-pages (#t)  x\n  backend ('ps)  Possible values are 'ps, 'cairo, and 'svg.\n",
                )
                .unwrap(),
                DiscoverySource::Path,
            ),
            working_dir: output_dir.clone(),
            output_dir,
            include_paths: Vec::new(),
            timeout: None,
            approval: crate::trust::Approval::for_level(crate::trust::TrustLevel::Trusted),
        }
    }

    #[tokio::test]
    async fn a_preview_request_overrides_the_profile_to_preview() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(RecordingRunner::default());
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(cache.path()).unwrap()).unwrap(),
        );
        let scheduler = Scheduler::new(
            runner.clone(),
            store,
            SchedulerOptions {
                debounce: std::time::Duration::from_millis(1),
                max_concurrency: 1,
            },
        );

        build(
            &scheduler,
            request(dir.path()),
            BuildTier::Preview,
            Priority::UserInitiated,
            BuildSinks::default(),
        )
        .await
        .unwrap();

        assert_eq!(runner.profiles_seen.lock().unwrap().as_slice(), ["preview"]);
    }

    #[tokio::test]
    async fn a_full_request_leaves_the_caller_s_profile_alone() {
        let dir = tempfile::tempdir().unwrap();
        let cache = tempfile::tempdir().unwrap();
        let runner = Arc::new(RecordingRunner::default());
        let store = ArtifactStore::new(
            VfsPath::new(camino::Utf8Path::from_path(cache.path()).unwrap()).unwrap(),
        );
        let scheduler = Scheduler::new(
            runner.clone(),
            store,
            SchedulerOptions {
                debounce: std::time::Duration::from_millis(1),
                max_concurrency: 1,
            },
        );

        build(
            &scheduler,
            request(dir.path()),
            BuildTier::Full,
            Priority::UserInitiated,
            BuildSinks::default(),
        )
        .await
        .unwrap();

        assert_eq!(runner.profiles_seen.lock().unwrap().as_slice(), ["check"]);
    }
}
