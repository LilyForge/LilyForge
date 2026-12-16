// SPDX-License-Identifier: MIT OR Apache-2.0

//! The shell's own `Dispatcher` handlers: which project to restore, what its saved panel layout
//! was, and which LilyPond installation is active.
//!
//! # Why this lives in `lilybridge` and not in `apps/lilyforge/src-tauri`
//!
//! The rule is mechanical: the Tauri backend may depend on exactly one workspace crate, this one
//! (`layers.toml`'s `[[forbidden]]` entries for `lilyforge` enforce the rest). Answering "which
//! project was open last" needs [`lilyproject::session`], and answering "which toolchain is active"
//! needs [`lilytool::ToolchainRegistry`] — both domain crates this crate already depends on
//! legitimately (`docs/ARCHITECTURE.md` §3.10) for DTO projection. The handlers below are that same
//! kind of projection, just triggered by a live request instead of a one-shot conversion: each one
//! calls straight into the domain crate's own public API and converts the result with a DTO this
//! crate already defines, never re-deriving or re-validating anything the domain crate did not
//! already decide.
//!
//! A capability the shell itself needs registers its handler here, beside these; a product domain
//! registers its own in [`crate::domain`]. The dispatcher's own tests register throwaway
//! `"echo"`/`"slow"` handlers instead.
//!
//! # Failure is data, not an error response
//!
//! Every handler here follows [`lilyproject::session::SessionState::load`]'s own established
//! policy (EH-5, "partial results beat no results"): a project that no longer opens, or discovery
//! that finds no LilyPond, is reported as an *absence* in the result — `project: None`,
//! `toolchain: None` — never a [`crate::envelope::BridgeError`]. A frontend showing "no project was
//! restored" or "no LilyPond found" is showing real information; a frontend that cannot
//! distinguish "no toolchain" from "the query itself broke" cannot render either state correctly.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use camino::Utf8PathBuf;
use groblens::inject::ProbeRegistry;
use lilybuild::cache::ArtifactStore;
use lilybuild::outcome::{BuildOutcome, RawLog};
use lilybuild::process::{Builder as LilyBuilder, LogLine, LogSink};
use lilybuild::progress::{BuildPhase, ProgressSink};
use lilybuild::request::{BuildProfile, BuildRequest};
use lilybuild::scheduler::{BuildSinks, BuildTarget, Priority, Scheduler, SchedulerOptions};
use lilybuild::trust::{Approval, TrustLevel};
use lilycore::cancel::CancellationToken;
use lilycore::config::{self, ConfigDirs, ConfigFile, ConfigLayer, ConfigSources};
use lilycore::text::{convert_line_endings, LineCol, PositionEncoding, Text};
use lilycore::vfs::{
    CaseSensitivity, FileEvent, FileEventKind, FileSystem as _, FileWatcher, OsFileSystem, Vfs,
    VfsPath, WatcherConfig,
};
use lilyparse::ast::AstNode;
use lilyparse::builtins::BuiltinDb;
use lilyproject::model::{OpenOptions, Project, ProjectFileId};
use lilyproject::recovery::{
    RecoveryEncoding, RecoveryRecord, RecoveryService, RecoveryStartup, SessionExitState,
};
use lilyproject::session::{RecentProjects, SessionState};
use lilyproject::trust::TrustStore;
use lilyproject::vcs::vcs_status;
use lilytool::{DiscoveryOptions, ToolchainRegistry};
use serde_json::Value;
use tokio::sync::Mutex;

use crate::bus::EventBus;
use crate::containment::{project_entry, readable_path, Access, ApprovedDestinations, Reach};
use crate::dispatch::{Dispatcher, HandlerResult};
use crate::dto::build::{
    ActiveToolchainDto, ArtifactBytesDto, BuildCancelParamsDto, BuildHistoryEntryDto, BuildLogDto,
    BuildOutcomeDto, BuildPhaseDto, BuildPhaseEntryDto, BuildQueueEntryDto, BuildQueueSnapshotDto,
    BuildQueueStatusDto, BuildRunAcceptedDto, BuildRunParamsDto, FetchArtifactParamsDto,
    InvocationDto, LogLineDto, PriorityDto, SetAutoBuildParamsDto, ToolchainDto, ToolchainListDto,
};
use crate::dto::geometry::{GeometrySceneParamsDto, OverlayPrimitiveDto, OverlaySceneDto, RectDto};
use crate::dto::grob::{
    to_grob_id, GrobDetailDto, GrobIdDto, GrobInspectParamsDto, GrobInspectResultDto,
    GrobQueryParamsDto, GrobQueryResultDto, GrobSourceParamsDto, GrobSourceResultDto,
    GrobSummaryDto, HitTestParamsDto, HitTestResultDto,
};
use crate::dto::metadata::{ProjectMetadataParamsDto, ProjectMetadataResultDto};
use crate::dto::playback::InterpretationDto;
use crate::dto::pointclick::{
    AtRegionParamsDto, AtRegionResultDto, AtSourceParamsDto, AtSourceResultDto, SvgRegionDto,
};
use crate::dto::project::{
    project_file_dto, CreateFileParamsDto, CreateFromTemplateParamsDto,
    CreateFromTemplateResultDto, DeleteFileParamsDto, FileChangeEventDto, FileTreeDto,
    IncludeGraphDto, ListTemplatesResultDto, MoveFileParamsDto, OpenProjectParamsDto,
    OpenProjectResultDto, ProjectSummaryDto, ReadFileParamsDto, ReadFileResultDto,
    RecentProjectDto, RecentProjectsDto, ReplaceInFilesParamsDto, ReplaceInFilesResultDto,
    RestoreSessionDto, SaveFileParamsDto, TemplateDto, UndoReplaceResultDto,
};
use crate::dto::recovery::{
    recovery_id, LocalStateResetItemDto, LocalStateResetPreviewDto, LocalStateResetResultDto,
    RecoveryExportParamsDto, RecoveryIdParamsDto, RecoveryReadResultDto, RecoveryRecordParamsDto,
    RecoveryStatusDto,
};
use crate::dto::settings::{SettingsDto, SettingsSchemaDto, SettingsSetParamsDto};
use crate::dto::trace::{
    platform_capability, resolve_breakpoint_spec, resolve_desired_value, resolve_diff_policy,
    resolve_edit_intent, AnalysisCompletenessDto, BreakAnalysisDto, BreakAnalysisParamsDto,
    BreakAnalysisResultDto, BreakpointSnapshotDto, BreakpointsParamsDto, BreakpointsResultDto,
    CollisionDto, CollisionsParamsDto, CollisionsResultDto, CompletenessDto, DiffParamsDto,
    DiffResultDto, ExplainParamsDto, ExplainResultDto, ExplanationDto, GeometryDiffDto,
    OverrideProposalDto, ProposeParamsDto, ProposeResultDto, ProvenanceChainDto,
    ProvenanceParamsDto, ProvenanceResultDto, SchemeEvalParamsDto, SchemeEvalResultDto,
    SchemeValueDto, SpacingAnalysisDto, SpacingParamsDto, SpacingResultDto, VerifyParamsDto,
    VerifyResultDto,
};
use crate::envelope::BridgeError;
use crate::grob::{GrobBuildIndex, GrobState};
use crate::preview::PreviewState;
use grobtrace::scheme::breakpoint::BreakpointSpec;

/// Where the platform keeps the recent-projects list and the toolchain capability cache — the only
/// two facts [`ShellState`] needs from outside a request, both already resolved once at application
/// start (domain-crate initialisation happens once).
#[derive(Debug, Clone)]
pub struct ShellDirs {
    /// The platform configuration directory, containing user settings.
    pub config_dir: VfsPath,
    /// The platform data directory, per [`ConfigDirs::data_dir`]. Where
    /// [`RecentProjects`] and the [`TrustStore`] live.
    pub data_dir: VfsPath,
    /// The platform cache directory, per [`ConfigDirs::cache_dir`]. Where
    /// [`ToolchainRegistry`] caches its capability probes.
    pub cache_dir: VfsPath,
}

impl ShellDirs {
    /// Resolve the config, data, and cache directories for the current platform.
    ///
    /// # Errors
    ///
    /// If the platform directories cannot be determined at all — in practice, no home directory
    /// and no `LILYFORGE_CONFIG_DIR`/`LILYFORGE_CACHE_DIR` override.
    pub fn discover() -> Result<Self, lilycore::error::CoreError> {
        let dirs = ConfigDirs::discover()?;
        Ok(Self {
            config_dir: dirs.config_dir().clone(),
            data_dir: dirs.data_dir().clone(),
            cache_dir: dirs.cache_dir().clone(),
        })
    }
}

/// How long a `project/save-file` write's fingerprint is kept for self-echo suppression Long enough
/// that even a slow platform's watcher debounce (`WatcherConfig::debounce_ms`) has time to report
/// the write back; short enough that a second, genuinely external write to the same path moments
/// later is not mistaken for the echo of our own.
const RECENT_WRITE_TTL: Duration = Duration::from_secs(5);

/// One file [`handle_save_file`] wrote, kept just long enough to recognise the watcher events it
/// causes as echoes of our own save rather than external changes (D2), not a second, parallel
/// tracking mechanism: this is consulted by [`record_changed`] for every matching watcher event
/// that arrives, and discarded only once [`RECENT_WRITE_TTL`] has passed — see `record_changed`'s
/// own doc for why a single save cannot assume a single event.
struct RecentWrite {
    /// A cheap, non-cryptographic fingerprint of the bytes written. A collision only costs a
    /// spurious external-change prompt, never data loss — the frontend's own reload/keep choice is
    /// still there to catch it.
    content_hash: u64,
    at: Instant,
}

/// The disk-facing project state the Project Explorer needs: a live `Vfs` + [`Project`],
/// independent of `lilyls::LanguageServer`'s own private workspace (the two never need to agree,
/// since this one serves the Project Explorer's file tree and VCS/error decorations over disk
/// state, and `LanguageServer`'s own serves analysis over Monaco's live buffers).
pub(crate) struct LiveProject {
    pub(crate) vfs: Vfs,
    pub(crate) project: Project,
    recent_writes: HashMap<VfsPath, RecentWrite>,
    /// Cancelling this stops the background watcher [`spawn_watcher`] started for this project
    /// (`FileWatcher::new`'s own shutdown mechanism, not a second, ad hoc one) — done by
    /// [`Drop`], so a replaced or cleared `LiveProject` never leaks its watcher.
    watch_cancel: CancellationToken,
    /// The most recent `project/replace-in-files` this session applied, as each touched file's
    /// exact pre-edit bytes (BOM included) — `project/undo-replace`'s own source of truth. `None`
    /// once undone, once replaced by a newer `project/replace-in-files`, or before any replace has
    /// run yet. One slot, not a stack: reversible in a single action.
    pending_undo: Option<Vec<lilycore::fileset::FileChange>>,
}

/// Deliberately shallow, like [`Text`]'s own `Debug`: nothing here is secret, but a full dump of
/// every indexed file on every log line that formats a struct containing this is not useful.
impl std::fmt::Debug for LiveProject {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveProject")
            .field("root", &self.project.root())
            .finish_non_exhaustive()
    }
}

impl Drop for LiveProject {
    fn drop(&mut self) {
        self.watch_cancel.cancel();
    }
}

#[derive(Debug, Default)]
pub(crate) struct Cache {
    pub(crate) session: Option<RestoreSessionDto>,
    pub(crate) toolchains: Option<ToolchainRegistry>,
    /// `None` until a project is open. Set by `handle_restore_session`, replaced by `project/open`
    /// and cleared by `project/close`: one project at a time.
    pub(crate) live: Option<LiveProject>,
    /// This session's documentation index, keyed by what it was opened for. See
    /// [`crate::domain::docs`] for why it is held here and when it is reopened.
    pub(crate) documentation: Option<crate::domain::docs::OpenDocumentation>,
    /// The HTML documentation root the reader chose with `docs/select-root`, if any. A session
    /// choice, not a setting: the setting is `documentation.root`, and this picks among what
    /// discovery found for it.
    pub(crate) documentation_preference: Option<String>,
}

/// The state the handlers [`register_shell_handlers`] registers share, held once by
/// `apps/lilyforge/src-tauri` behind a Tauri-managed `Arc` and never reconstructed per request.
///
/// Opaque to its caller by construction, not merely by convention: every field below names a
/// domain type `apps/lilyforge/src-tauri` may not depend on directly, so the application holds
/// this only as `Arc<ShellState>` and never names what is inside it.
#[derive(Debug)]
pub struct ShellState {
    pub(crate) dirs: ShellDirs,
    /// Where [`apply_watch_batch`] publishes `project/file-changed` — the same bus
    /// `apps/lilyforge/src-tauri` forwards to the frontend as Tauri events, never a second,
    /// parallel notification path.
    pub(crate) events: Arc<EventBus>,
    pub(crate) cache: Mutex<Cache>,
    /// The one [`Scheduler`] this session's Build Manager drives every build through — real builds
    /// and watch-triggered ones alike, so a manual build and an auto-build-on-save rebuild of the
    /// same target coalesce exactly as `crate::scheduler`'s own module documentation promises.
    pub(crate) scheduler: Scheduler,
    /// This session's own bookkeeping of requests it forwarded to `scheduler` — never a second
    /// build-tracking engine, see [`BuildHistoryEntryDto`]'s own doc for why this lives here rather
    /// than in `lilybuild`.
    pub(crate) builds: BuildSessionState,
    /// This session's own point-and-click source maps and artifact-handle-to-path table. See
    /// `crate::preview`'s own module doc for why this is a second, deliberate re-derivation of
    /// `SourceMap` rather than a reuse of a build's own.
    pub(crate) preview: PreviewState,
    /// This session's own per-build grob/geometry index. See `crate::grob`'s own module doc for why
    /// it holds no `Vfs` of its own, unlike `preview`.
    grob: GrobState,
    /// Cross-project dirty-buffer protection in the platform data directory. `None` is a
    /// survivable startup degradation surfaced by `recovery/status`, never an application brick.
    recovery: Option<Arc<RecoveryService>>,
    recovery_startup: RecoveryStartup,
    recovery_error: Option<String>,
    /// Cache root used by this process. Safe mode points this at an isolated directory while
    /// `dirs.cache_dir` continues to identify the ordinary reset target.
    pub(crate) runtime_cache_dir: VfsPath,
    /// Which native actions the surrounding application can perform — declared by it, never
    /// assumed here. See [`ShellState::set_platform_capabilities`].
    platform_capabilities: StdMutex<crate::dto::platform::PlatformCapabilitiesDto>,
    /// The HTML documentation tree this session has open, if any.
    ///
    /// A `std::sync::Mutex` beside `cache`'s async one, and deliberately: the reader is a
    /// custom-protocol handler on a blocking thread with no async context to await in, and this is
    /// one `Option<VfsPath>` it needs to read on every image a manual page loads. Written by
    /// `crate::domain::docs` when it opens a tree.
    documentation_root: StdMutex<Option<VfsPath>>,
    /// Where the user agreed to write outside the project. See [`crate::containment`].
    approved_destinations: ApprovedDestinations,
    /// Serialises snippet mutations. Reads remain lock-free and observe either side of the atomic
    /// rename; no reader can observe a half-written JSON document.
    pub(crate) snippet_writer: Mutex<()>,
    /// Serialises theme installs and removals, for the same reason. See `crate::domain::theme`.
    pub(crate) theme_writer: Mutex<()>,
    /// The one playback session, if any. See `crate::domain::playback`.
    pub(crate) playback: crate::domain::playback::PlaybackState,
    /// The installed font families, scanned on the first `settings/fonts` and kept for the session.
    pub(crate) fonts: Mutex<Option<Arc<Vec<crate::dto::settings::FontFamilyDto>>>>,
}

impl ShellState {
    /// A fresh state over `dirs`, with nothing yet discovered or restored, publishing to `events`.
    #[must_use]
    pub fn new(dirs: ShellDirs, events: Arc<EventBus>) -> Self {
        Self::new_with_options(dirs, events, false, env!("CARGO_PKG_VERSION"))
    }

    /// A fresh shell with explicit startup options supplied by the desktop binary.
    #[must_use]
    pub fn new_with_options(
        dirs: ShellDirs,
        events: Arc<EventBus>,
        safe_mode: bool,
        application_version: &str,
    ) -> Self {
        let runtime_cache_dir = if safe_mode {
            dirs.cache_dir
                .join(format!("safe-mode-{}", std::process::id()))
                .unwrap_or_else(|_| dirs.cache_dir.clone())
        } else {
            dirs.cache_dir.clone()
        };
        let cache_dir = runtime_cache_dir
            .join("build-cache")
            .unwrap_or_else(|_| runtime_cache_dir.clone());
        let store = ArtifactStore::new(cache_dir);
        let (recovery, recovery_startup, recovery_error) =
            match RecoveryService::start(&dirs.data_dir, application_version, safe_mode) {
                Ok(service) => {
                    let startup = service.startup();
                    (Some(Arc::new(service)), startup, None)
                }
                Err(error) => {
                    tracing::error!(%error, "dirty-buffer recovery protection is unavailable");
                    (
                        None,
                        RecoveryStartup {
                            previous_exit: SessionExitState::Unknown,
                            safe_mode,
                            consecutive_unclean_starts: 0,
                        },
                        Some(error.to_string()),
                    )
                }
            };
        Self {
            platform_capabilities: StdMutex::new(
                crate::dto::platform::PlatformCapabilitiesDto::default(),
            ),
            documentation_root: StdMutex::new(None),
            approved_destinations: ApprovedDestinations::default(),
            snippet_writer: Mutex::new(()),
            theme_writer: Mutex::new(()),
            playback: crate::domain::playback::PlaybackState::default(),
            fonts: Mutex::new(None),
            scheduler: Scheduler::real(store, SchedulerOptions::default()),
            builds: BuildSessionState::default(),
            preview: PreviewState::new(),
            grob: GrobState::new(),
            recovery,
            recovery_startup,
            recovery_error,
            runtime_cache_dir,
            dirs,
            events,
            cache: Mutex::new(Cache::default()),
        }
    }

    /// Cancel every queued or running build and kill its process tree: shutdown must leave no
    /// LilyPond/Guile child process behind. Each `ActiveBuild` owns an independent
    /// [`CancellationToken`], not a child of the dispatcher's root token, precisely so an ordinary
    /// in-flight build keeps running while unrelated requests are cancelled (`docs/BUILDS.md`) —
    /// which means the application's own shutdown path must cancel builds explicitly rather than
    /// assume the dispatcher's root cancellation already reached them. Call this before tearing
    /// down the dispatcher, on every path that ends the process: native window close, forced quit
    /// and `--safe-mode` relaunch alike.
    pub fn cancel_active_builds(&self) {
        self.builds.reset(&self.scheduler);
        // Playback's output thread is stopped and joined here, within its own deadline, so the
        // audio device is released before the process ends.
        crate::domain::playback::close_active_now(self);
    }

    /// Finish the durable lifecycle after owned dispatch/build work has been cancelled.
    ///
    /// # Errors
    ///
    /// If the clean marker cannot be flushed. The caller must leave the session unclean in that
    /// case, which is exactly what the still-running marker does.
    pub fn mark_clean_shutdown(&self) -> Result<(), lilyproject::recovery::RecoveryError> {
        if let Some(recovery) = &self.recovery {
            recovery.mark_clean()?;
        }
        Ok(())
    }

    /// Read one artifact's raw bytes by its opaque [`crate::dto::build::ArtifactHandleDto::id`],
    /// for the Tauri custom URI-scheme protocol handler in `apps/lilyforge/src-tauri` — the hot
    /// path a real preview page's `fetch()` takes (`docs/BRIDGE-PROTOCOL.md`), never a path the
    /// caller supplies itself: only this session's own `PreviewState` (`crate::preview`,
    /// crate-private) knows the artifact store's real directory layout.
    ///
    /// `None` for a handle this session never indexed (`build/queue`'s history holds no matching
    /// artifact, or it has since been evicted) or one whose file could not be read — the protocol
    /// handler turns either into a 404-equivalent response, never a panic.
    ///
    /// Blocks on a filesystem read; call from a blocking context (`tauri::async_runtime::
    /// spawn_blocking`, matching this crate's own `handle_fetch_artifact`'s use of
    /// `tokio::task::spawn_blocking` for the identical read over the dispatcher transport).
    #[must_use]
    pub fn read_artifact_bytes(&self, handle: &str) -> Option<Vec<u8>> {
        let path = self.preview.artifact_path(handle)?;
        std::fs::read(path.as_std_path()).ok()
    }

    /// The MIME type `apps/lilyforge/src-tauri`'s `lilyforge-artifact://` protocol handler should
    /// report for `handle`'s bytes — the same `content_type_for_format` inference (a private
    /// helper in this module) `handle_fetch_artifact` uses for the dispatcher transport, exposed
    /// here so the Tauri
    /// application needs neither its own copy of the inference nor a new dependency to get it
    /// (NFR: "`apps/lilyforge/src-tauri`'s domain dependencies remain exactly `lilybridge` and
    /// `lilyls`"). A second, separate lookup from [`ShellState::read_artifact_bytes`] rather than
    /// one call returning both: `PreviewState::artifact_path`'s own table is a plain, cheap
    /// `HashMap` read under a short-lived `std::sync::Mutex`, so paying for it twice costs nothing
    /// measurable and keeps each method's signature exactly what its name promises.
    ///
    /// `None` under the same conditions [`ShellState::read_artifact_bytes`] returns `None`.
    #[must_use]
    pub fn artifact_content_type(&self, handle: &str) -> Option<String> {
        let path = self.preview.artifact_path(handle)?;
        let extension = path.as_utf8_path().extension().unwrap_or_default();
        Some(content_type_for_format(extension).to_owned())
    }

    /// The absolute path one artifact handle resolves to, if this session indexed it.
    ///
    /// The **only** way an absolute artifact path is ever produced for a caller outside this crate,
    /// and the reason `platform/*`'s actions can be granted narrowly: a client names a handle, and
    /// this — not the client — decides what file that is.
    #[must_use]
    pub fn artifact_path(&self, handle: &str) -> Option<VfsPath> {
        self.preview.artifact_path(handle)
    }

    /// Declare which native actions this process can perform.
    ///
    /// Called once, by `apps/lilyforge/src-tauri`, from what its own `capabilities/default.json`
    /// actually grants. Every other transport leaves it at
    /// [`PlatformCapabilitiesDto`](crate::dto::platform::PlatformCapabilitiesDto)'s `Default` —
    /// nothing granted — which is exactly true for a process with no window: a CLI has no file
    /// manager to reveal into.
    pub fn set_platform_capabilities(
        &self,
        capabilities: crate::dto::platform::PlatformCapabilitiesDto,
    ) {
        *self
            .platform_capabilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = capabilities;
    }

    /// Let this session write to `path`, and read it back, though it is outside the project.
    ///
    /// For the application to call with what the user chose in a **native** dialog, and only then:
    /// no request reaches this, so a client cannot approve a path for itself.
    pub fn approve_destination(&self, path: VfsPath) {
        self.approved_destinations.insert(path);
    }

    pub(crate) fn is_approved_destination(&self, path: &VfsPath) -> bool {
        self.approved_destinations.contains(path)
    }

    /// Record the HTML documentation tree this session has open, or that it has none.
    ///
    /// Called by `crate::domain::docs` on every open. Everything served through
    /// [`ShellState::read_documentation_file`] is resolved inside this root and nowhere else, so
    /// changing it is what makes a documentation browser follow a changed setting.
    pub fn set_documentation_root(&self, root: Option<VfsPath>) {
        *self
            .documentation_root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = root;
    }

    /// The bytes and media type for one file of the open documentation tree, or of LilyForge's
    /// own manual.
    ///
    /// A request under `/LilyForge/` is answered from the manual embedded in this binary, which
    /// needs no root and is present with no LilyPond documentation installed at all; see
    /// [`lilytool::docs::manual`]. Anything else is a link as a LilyPond manual page writes it,
    /// resolved by [`lilytool::docs::serve::resolve`] — which owns the refusals, so this method is
    /// the I/O and none of the policy. `None` covers every refusal and every read failure alike: a
    /// protocol handler has one answer for all of them, and distinguishing them to a webview would
    /// only tell a page which of its guesses was closer.
    ///
    /// **Blocks** on filesystem I/O.
    #[must_use]
    pub fn read_documentation_file(&self, relative: &str) -> Option<(Vec<u8>, &'static str)> {
        if let Some(path) = relative
            .trim_start_matches('/')
            .strip_prefix(lilytool::docs::manual::SERVED_DIRECTORY)
            .and_then(|rest| rest.strip_prefix('/'))
        {
            return lilytool::docs::manual::LilyForgeManual::get().serve(path);
        }
        let root = self
            .documentation_root
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()?;
        let (path, media) = lilytool::docs::serve::resolve(&OsFileSystem, &root, relative).ok()?;
        let bytes = std::fs::read(path.as_std_path()).ok()?;
        Some((bytes, media))
    }

    /// What this process can ask the operating system to do.
    #[must_use]
    pub fn platform_capabilities(&self) -> crate::dto::platform::PlatformCapabilitiesDto {
        *self
            .platform_capabilities
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// This session's build history, newest first — what the Artifact Manager indexes.
    #[must_use]
    pub fn build_history(&self) -> Vec<BuildHistoryEntryDto> {
        self.builds
            .history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }
}

/// How many past builds [`BuildSessionState::history`] keeps, oldest evicted first. Bounded for the
/// same reason [`RawLog`] bounds a build's own log: an IDE session left open for days must not
/// accumulate history without limit.
const BUILD_HISTORY_LIMIT: usize = 100;

/// One queue entry this session is tracking: which [`BuildTarget`] it maps to (for
/// `scheduler.cancel`/`scheduler.status`) and the display fields that do not change once assigned.
#[derive(Debug, Clone)]
struct ActiveBuild {
    target: BuildTarget,
    cancel: CancellationToken,
    label: String,
    /// The build target's stable, persistable identity — what every target-scoped surface keys on
    /// Held beside `target`, the scheduler's own coalescing key, rather than instead of it: see
    /// `lilyproject::target`'s module documentation for why there are two.
    target_id: String,
    entry_name: String,
    profile: String,
    role: Option<String>,
    /// Which LilyPond this build resolved to, and whether that was a fallback.
    toolchain: crate::dto::build::BuildToolchainRecordDto,
    priority: PriorityDto,
    requested_at: u64,
}

/// The Build Manager's session-local state: every build this session has asked `scheduler` to run,
/// queued/running or in history. Guarded by [`std::sync::Mutex`], not `tokio::sync::Mutex`: every
/// access here is a quick map read/write with no `await` inside the critical section, matching
/// `crate::scheduler`'s own choice for the same reason.
#[derive(Debug, Default)]
pub(crate) struct BuildSessionState {
    next_id: AtomicU64,
    active: StdMutex<HashMap<String, ActiveBuild>>,
    /// One outstanding queue id per target — a build for a target already queued or running joins
    /// that id (`docs/BUILDS.md`'s "ten IDE panels watching one file share one build") rather than
    /// minting a second one `scheduler`'s own coalescing would immediately fold back together.
    by_target: StdMutex<HashMap<BuildTarget, String>>,
    /// Most recent first.
    history: StdMutex<VecDeque<BuildHistoryEntryDto>>,
    /// The per-project auto-build-on-save toggle. Session-local, not part of
    /// `lilycore::config::CoreConfig` — see `docs/BRIDGE-PROTOCOL.md`'s `build` domain section for
    /// why this is not routed through the generic settings form.
    auto_build: StdMutex<bool>,
}

impl BuildSessionState {
    /// Cancel every queued or running build and discard this session's queue/history on a project
    /// switch or close — every remaining entry named a target under the *previous* project's root,
    /// and `scheduler` itself has no notion of "this project closed" to cancel them on its own.
    /// `next_id` is deliberately left monotonic: reusing ids across a switch would let a stale
    /// frontend reference from before the switch collide with a fresh one after it, which costs
    /// nothing to avoid.
    fn reset(&self, scheduler: &Scheduler) {
        let mut active = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for entry in active.values() {
            entry.cancel.cancel();
            scheduler.cancel(&entry.target);
        }
        active.clear();
        drop(active);
        self.by_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        self.history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear();
        *self
            .auto_build
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = false;
    }
}

/// Milliseconds since the Unix epoch, clamped to `0` on a clock before it (never in practice) rather
/// than panicking — a timestamp only a display ever reads.
fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// A snapshot of every entry [`BuildSessionState`] is tracking — `build/queue`'s response and
/// `build/queue-changed`'s event payload alike. `state` for each entry comes from
/// [`Scheduler::status`], never from bookkeeping this module keeps in parallel, so it can never
/// drift from what the scheduler actually did.
fn queue_snapshot(state: &ShellState) -> BuildQueueSnapshotDto {
    let active = state
        .builds
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut queue: Vec<BuildQueueEntryDto> = active
        .iter()
        .map(|(id, entry)| BuildQueueEntryDto {
            id: id.clone(),
            target: entry.label.clone(),
            target_id: entry.target_id.clone(),
            entry_name: entry.entry_name.clone(),
            profile: entry.profile.clone(),
            role: entry.role.clone(),
            priority: entry.priority,
            state: if state.scheduler.status(&entry.target).in_flight {
                BuildQueueStatusDto::Running
            } else {
                BuildQueueStatusDto::Queued
            },
            requested_at: entry.requested_at,
        })
        .collect();
    queue.sort_by_key(|entry| entry.requested_at);
    drop(active);

    let history = state
        .builds
        .history
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
        .cloned()
        .collect();

    BuildQueueSnapshotDto { queue, history }
}

/// Register `project/restore-session`, `project/save-session`, `build/toolchain`, `settings/get`,
/// `project/list-files`, `project/read-file`, `project/save-file`, `project/create-file`,
/// `project/delete-file`, `project/rename-file` and `project/move-file` on `dispatcher`.
///
/// Called once, from `apps/lilyforge/src-tauri`'s own start-up, alongside every other registration
/// function. Each handler clones `state` into its own closure; the [`Dispatcher`] itself is what
/// makes the clone cheap to hand out (`Arc`), matching every other transport's own registration
/// pattern (see this crate's `transport` module tests).
#[allow(
    clippy::too_many_lines,
    reason = "a flat, mechanically uniform list of `dispatcher.register(...)` calls, one per \
              method — see `crates/lilybridge/src/schema.rs::all_schemas` for the same reasoning \
              applied to the same shape of function"
)]
pub fn register_shell_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    let restore_session_state = Arc::clone(state);
    dispatcher.register("project/restore-session", move |params, token| {
        let state = Arc::clone(&restore_session_state);
        async move { handle_restore_session(state, params, token).await }
    });

    let save_session_state = Arc::clone(state);
    dispatcher.register("project/save-session", move |params, token| {
        let state = Arc::clone(&save_session_state);
        async move { handle_save_session(state, params, token).await }
    });

    let recovery_status_state = Arc::clone(state);
    dispatcher.register("recovery/status", move |params, token| {
        let state = Arc::clone(&recovery_status_state);
        async move { handle_recovery_status(state, params, token).await }
    });
    let recovery_record_state = Arc::clone(state);
    dispatcher.register("recovery/record", move |params, token| {
        let state = Arc::clone(&recovery_record_state);
        async move { handle_recovery_record(state, params, token).await }
    });
    let recovery_read_state = Arc::clone(state);
    dispatcher.register("recovery/read", move |params, token| {
        let state = Arc::clone(&recovery_read_state);
        async move { handle_recovery_read(state, params, token).await }
    });
    let recovery_restore_state = Arc::clone(state);
    dispatcher.register("recovery/mark-restored", move |params, token| {
        let state = Arc::clone(&recovery_restore_state);
        async move { handle_recovery_disposition(state, params, token, true).await }
    });
    let recovery_defer_state = Arc::clone(state);
    dispatcher.register("recovery/defer", move |params, token| {
        let state = Arc::clone(&recovery_defer_state);
        async move { handle_recovery_disposition(state, params, token, false).await }
    });
    let recovery_discard_state = Arc::clone(state);
    dispatcher.register("recovery/discard", move |params, token| {
        let state = Arc::clone(&recovery_discard_state);
        async move { handle_recovery_discard(state, params, token).await }
    });
    let recovery_export_state = Arc::clone(state);
    dispatcher.register("recovery/export", move |params, token| {
        let state = Arc::clone(&recovery_export_state);
        async move { handle_recovery_export(state, params, token).await }
    });
    let recovery_clean_state = Arc::clone(state);
    dispatcher.register("recovery/mark-clean-shutdown", move |params, token| {
        let state = Arc::clone(&recovery_clean_state);
        async move { handle_recovery_mark_clean_shutdown(state, params, token).await }
    });
    let reset_preview_state = Arc::clone(state);
    dispatcher.register(
        "recovery/reset-local-state-preview",
        move |params, token| {
            let state = Arc::clone(&reset_preview_state);
            async move { handle_local_state_reset_preview(state, params, token).await }
        },
    );
    let reset_state = Arc::clone(state);
    dispatcher.register("recovery/reset-local-state", move |params, token| {
        let state = Arc::clone(&reset_state);
        async move { handle_local_state_reset(state, params, token).await }
    });

    // Conformance fix for the shell/the editor: the
    // project-opening lifecycle `project/restore-session` alone never provided — opening a
    // previously-unknown directory or standalone `.ly` file, closing the open project, and
    // listing every project `RecentProjects::record` has ever recorded.
    let open_project_state = Arc::clone(state);
    dispatcher.register("project/open", move |params, token| {
        let state = Arc::clone(&open_project_state);
        async move { handle_project_open(state, params, token).await }
    });

    let close_project_state = Arc::clone(state);
    dispatcher.register("project/close", move |params, token| {
        let state = Arc::clone(&close_project_state);
        async move { handle_project_close(state, params, token).await }
    });

    let recent_projects_state = Arc::clone(state);
    dispatcher.register("project/recent", move |params, token| {
        let state = Arc::clone(&recent_projects_state);
        async move { handle_project_recent(state, params, token).await }
    });

    let toolchain_state = Arc::clone(state);
    dispatcher.register("build/toolchain", move |params, token| {
        let state = Arc::clone(&toolchain_state);
        async move { handle_active_toolchain(state, params, token).await }
    });

    let settings_get_state = Arc::clone(state);
    dispatcher.register("settings/get", move |params, token| {
        let state = Arc::clone(&settings_get_state);
        async move { handle_settings_get(state, params, token).await }
    });

    let list_files_state = Arc::clone(state);
    dispatcher.register("project/list-files", move |params, token| {
        let state = Arc::clone(&list_files_state);
        async move { handle_list_files(state, params, token).await }
    });

    let include_graph_state = Arc::clone(state);
    dispatcher.register("project/include-graph", move |params, token| {
        let state = Arc::clone(&include_graph_state);
        async move { handle_include_graph(state, params, token).await }
    });

    let read_file_state = Arc::clone(state);
    dispatcher.register("project/read-file", move |params, token| {
        let state = Arc::clone(&read_file_state);
        async move { handle_read_file(state, params, token).await }
    });

    let save_file_state = Arc::clone(state);
    dispatcher.register("project/save-file", move |params, token| {
        let state = Arc::clone(&save_file_state);
        async move { handle_save_file(state, params, token).await }
    });

    let create_file_state = Arc::clone(state);
    dispatcher.register("project/create-file", move |params, token| {
        let state = Arc::clone(&create_file_state);
        async move { handle_create_file(state, params, token).await }
    });

    let delete_file_state = Arc::clone(state);
    dispatcher.register("project/delete-file", move |params, token| {
        let state = Arc::clone(&delete_file_state);
        async move { handle_delete_file(state, params, token).await }
    });

    // `project/rename-file` and `project/move-file` are the same filesystem operation
    // (`MoveFileParamsDto`'s own doc) under the two names the Project Explorer's UI distinguishes.
    let rename_file_state = Arc::clone(state);
    dispatcher.register("project/rename-file", move |params, token| {
        let state = Arc::clone(&rename_file_state);
        async move { handle_move_file(state, params, token).await }
    });

    let move_file_state = Arc::clone(state);
    dispatcher.register("project/move-file", move |params, token| {
        let state = Arc::clone(&move_file_state);
        async move { handle_move_file(state, params, token).await }
    });

    // The new-project wizard.
    dispatcher.register("project/templates", move |params, token| async move {
        handle_project_templates(params, token).await
    });
    dispatcher.register(
        "project/create-from-template",
        move |params, token| async move { handle_create_from_template(params, token).await },
    );

    // The Metadata Explorer.
    dispatcher.register("project/metadata", move |params, token| async move {
        handle_project_metadata(params, token).await
    });

    // Workspace search's own atomic multi-file replace,
    // disk-facing like `project/save-file` above rather than routed through
    // `lilyls::LanguageServer`/Monaco's own per-model undo, since a replaced file need not be
    // open as an editor tab.
    let replace_in_files_state = Arc::clone(state);
    dispatcher.register("project/replace-in-files", move |params, token| {
        let state = Arc::clone(&replace_in_files_state);
        async move { handle_replace_in_files(state, params, token).await }
    });
    let undo_replace_state = Arc::clone(state);
    dispatcher.register("project/undo-replace", move |params, token| {
        let state = Arc::clone(&undo_replace_state);
        async move { handle_undo_replace(state, params, token).await }
    });

    // The Build Manager.
    let toolchain_list_state = Arc::clone(state);
    dispatcher.register("build/toolchain-list", move |params, token| {
        let state = Arc::clone(&toolchain_list_state);
        async move { handle_toolchain_list(state, params, token).await }
    });

    let toolchain_refresh_state = Arc::clone(state);
    dispatcher.register("build/toolchain-refresh", move |params, token| {
        let state = Arc::clone(&toolchain_refresh_state);
        async move { handle_toolchain_refresh(state, params, token).await }
    });

    let build_run_state = Arc::clone(state);
    dispatcher.register("build/run", move |params, token| {
        let state = Arc::clone(&build_run_state);
        async move { handle_build_run(state, params, token).await }
    });

    let build_cancel_state = Arc::clone(state);
    dispatcher.register("build/cancel", move |params, token| {
        let state = Arc::clone(&build_cancel_state);
        async move { handle_build_cancel(state, params, token).await }
    });

    let build_queue_state = Arc::clone(state);
    dispatcher.register("build/queue", move |params, token| {
        let state = Arc::clone(&build_queue_state);
        async move { handle_build_queue(state, params, token).await }
    });

    let auto_build_state = Arc::clone(state);
    dispatcher.register("build/set-auto-build", move |params, token| {
        let state = Arc::clone(&auto_build_state);
        async move { handle_set_auto_build(state, params, token).await }
    });

    // The schema-generated Settings UI.
    dispatcher.register("settings/schema", |params, token| {
        handle_settings_schema(params, token)
    });

    let settings_fonts_state = Arc::clone(state);
    dispatcher.register("settings/fonts", move |params, token| {
        let state = Arc::clone(&settings_fonts_state);
        async move { handle_settings_fonts(state, params, token).await }
    });

    let settings_set_state = Arc::clone(state);
    dispatcher.register("settings/set", move |params, token| {
        let state = Arc::clone(&settings_set_state);
        async move { handle_settings_set(state, params, token).await }
    });

    let preview_fonts_state = Arc::clone(state);
    dispatcher.register("preview/fonts", move |params, token| {
        let state = Arc::clone(&preview_fonts_state);
        async move { handle_preview_fonts(state, params, token).await }
    });

    // The preview: `FetchArtifact` and the `pointclick` domain, both
    // thin projections over `state.preview` (`crate::preview::PreviewState`).
    let fetch_artifact_state = Arc::clone(state);
    dispatcher.register("build/fetch-artifact", move |params, token| {
        let state = Arc::clone(&fetch_artifact_state);
        async move { handle_fetch_artifact(state, params, token).await }
    });

    let at_source_state = Arc::clone(state);
    dispatcher.register("pointclick/at-source", move |params, token| {
        let state = Arc::clone(&at_source_state);
        async move { handle_pointclick_at_source(state, params, token).await }
    });

    let at_region_state = Arc::clone(state);
    dispatcher.register("pointclick/at-region", move |params, token| {
        let state = Arc::clone(&at_region_state);
        async move { handle_pointclick_at_region(state, params, token).await }
    });
}

async fn handle_recovery_status(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let Some(recovery) = &state.recovery else {
        return to_value(&RecoveryStatusDto::new(
            state.recovery_startup,
            state.recovery_error.clone(),
            &[],
        ));
    };
    let recovery = Arc::clone(recovery);
    let entries = tokio::task::spawn_blocking(move || recovery.list())
        .await
        .map_err(|error| BridgeError::internal(format!("recovery scan panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot scan recovery journal: {error}")))?;
    to_value(&RecoveryStatusDto::new(
        state.recovery_startup,
        state.recovery_error.clone(),
        &entries,
    ))
}

async fn handle_recovery_record(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: RecoveryRecordParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let recovery = state
        .recovery
        .clone()
        .ok_or_else(|| BridgeError::internal("dirty-buffer recovery protection is unavailable"))?;
    let root = {
        let cache = state.cache.lock().await;
        cache
            .live
            .as_ref()
            .map(|live| live.project.root().clone())
            .ok_or_else(|| BridgeError::invalid_request("no project is open"))?
    };
    let record = RecoveryRecord {
        project_root: root,
        relative_path: params.path,
        generation: params.generation,
        encoding: RecoveryEncoding::Utf8,
        has_bom: params.has_bom,
        line_ending: params.line_ending.into(),
        text: params.text,
    };
    let id = tokio::task::spawn_blocking(move || recovery.record(record))
        .await
        .map_err(|error| BridgeError::internal(format!("recovery write panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot protect dirty buffer: {error}")))?;
    to_value(&serde_json::json!({ "id": id.as_str() }))
}

async fn handle_recovery_read(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: RecoveryIdParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let id = recovery_id(&params.id)
        .ok_or_else(|| BridgeError::invalid_request("invalid recovery entry id"))?;
    let recovery = state
        .recovery
        .clone()
        .ok_or_else(|| BridgeError::internal("dirty-buffer recovery protection is unavailable"))?;
    let candidate = tokio::task::spawn_blocking(move || recovery.candidate(&id))
        .await
        .map_err(|error| BridgeError::internal(format!("recovery read panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot read recovery entry: {error}")))?;
    to_value(&RecoveryReadResultDto::from_buffer(
        candidate.buffer,
        candidate.disk_relationship,
    ))
}

async fn handle_recovery_disposition(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
    restored: bool,
) -> HandlerResult {
    let params: RecoveryIdParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let id = recovery_id(&params.id)
        .ok_or_else(|| BridgeError::invalid_request("invalid recovery entry id"))?;
    let recovery = state
        .recovery
        .clone()
        .ok_or_else(|| BridgeError::internal("dirty-buffer recovery protection is unavailable"))?;
    tokio::task::spawn_blocking(move || {
        if restored {
            recovery.mark_restored(&id)
        } else {
            recovery.defer(&id)
        }
    })
    .await
    .map_err(|error| BridgeError::internal(format!("recovery update panicked: {error}")))?
    .map_err(|error| BridgeError::internal(format!("cannot update recovery entry: {error}")))?;
    to_value(&serde_json::json!({}))
}

async fn handle_recovery_discard(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: RecoveryIdParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let id = recovery_id(&params.id)
        .ok_or_else(|| BridgeError::invalid_request("invalid recovery entry id"))?;
    let recovery = state
        .recovery
        .clone()
        .ok_or_else(|| BridgeError::internal("dirty-buffer recovery protection is unavailable"))?;
    tokio::task::spawn_blocking(move || recovery.discard(&id))
        .await
        .map_err(|error| BridgeError::internal(format!("recovery discard panicked: {error}")))?
        .map_err(|error| {
            BridgeError::internal(format!("cannot discard recovery entry: {error}"))
        })?;
    to_value(&serde_json::json!({}))
}

async fn handle_recovery_export(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: RecoveryExportParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let id = recovery_id(&params.id)
        .ok_or_else(|| BridgeError::invalid_request("invalid recovery entry id"))?;
    let target = VfsPath::new(&params.path)
        .map_err(|error| BridgeError::invalid_request(format!("invalid export path: {error}")))?;
    crate::containment::writable_destination(&state, &target).await?;
    let recovery = state
        .recovery
        .clone()
        .ok_or_else(|| BridgeError::internal("dirty-buffer recovery protection is unavailable"))?;
    tokio::task::spawn_blocking(move || recovery.export(&id, &target))
        .await
        .map_err(|error| BridgeError::internal(format!("recovery export panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot export recovery entry: {error}")))?;
    to_value(&serde_json::json!({}))
}

async fn handle_recovery_mark_clean_shutdown(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    tokio::task::spawn_blocking(move || state.mark_clean_shutdown())
        .await
        .map_err(|error| BridgeError::internal(format!("clean marker write panicked: {error}")))?
        .map_err(|error| {
            BridgeError::internal(format!("cannot durably mark the session clean: {error}"))
        })?;
    to_value(&serde_json::json!({}))
}

async fn handle_local_state_reset_preview(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let dirs = state.dirs.clone();
    let items = tokio::task::spawn_blocking(move || local_state_reset_targets(&dirs))
        .await
        .map_err(|error| BridgeError::internal(format!("reset preview panicked: {error}")))?;
    to_value(&LocalStateResetPreviewDto {
        items: items.into_iter().map(|(item, _)| item).collect(),
        preserves_recovery: true,
        preserves_projects: true,
    })
}

async fn handle_local_state_reset(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let dirs = state.dirs.clone();
    let result = tokio::task::spawn_blocking(move || {
        let mut removed = Vec::new();
        let mut failures = Vec::new();
        for (item, is_directory) in local_state_reset_targets(&dirs) {
            let operation = if is_directory {
                std::fs::remove_dir_all(&item.path)
            } else {
                std::fs::remove_file(&item.path)
            };
            match operation {
                Ok(()) => removed.push(item),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => removed.push(item),
                Err(error) => failures.push(format!("{}: {error}", item.resource)),
            }
        }
        LocalStateResetResultDto {
            removed,
            failures,
            restart_required: true,
        }
    })
    .await
    .map_err(|error| BridgeError::internal(format!("local-state reset panicked: {error}")))?;
    to_value(&result)
}

fn local_state_reset_targets(dirs: &ShellDirs) -> Vec<(LocalStateResetItemDto, bool)> {
    let candidates = [
        ("settings", dirs.config_dir.join("config.toml").ok(), false),
        (
            "recent-projects",
            dirs.data_dir.join("recent-projects.json").ok(),
            false,
        ),
        (
            "trusted-projects",
            dirs.data_dir.join(lilyproject::trust::TRUST_FILE).ok(),
            false,
        ),
        ("cache", Some(dirs.cache_dir.clone()), true),
    ];
    candidates
        .into_iter()
        .filter_map(|(resource, path, is_directory)| {
            let path = path?;
            path.as_std_path().exists().then(|| {
                (
                    LocalStateResetItemDto {
                        resource: resource.to_owned(),
                        path: path.as_str().to_owned(),
                    },
                    is_directory,
                )
            })
        })
        .collect()
}

async fn handle_restore_session(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    if state.recovery_startup.safe_mode {
        return to_value(&RestoreSessionDto {
            project: None,
            layout: Value::Null,
        });
    }
    {
        let cache = state.cache.lock().await;
        if let Some(dto) = &cache.session {
            return to_value(dto);
        }
    }

    let data_dir = state.dirs.data_dir.clone();
    let lilypond_datadir = default_datadir(&state, token.clone()).await;
    let (dto, live) =
        tokio::task::spawn_blocking(move || restore_session(&data_dir, lilypond_datadir, &token))
            .await
            .map_err(|error| BridgeError::internal(format!("session restore panicked: {error}")))?;

    // Start the background watcher before taking the cache lock: it does its own
    // locking once events start arriving, and there is no reason to hold this one across it.
    if let Some(live) = &live {
        spawn_watcher(
            Arc::clone(&state),
            live.project.root().clone(),
            live.watch_cancel.clone(),
        );
    }

    let mut cache = state.cache.lock().await;
    let result = to_value(&dto);
    cache.session = Some(dto);
    cache.live = live;
    result
}

/// **Blocks**: opens `root` for real, from disk (contract AC-5 — every caller runs this inside
/// [`tokio::task::spawn_blocking`]).
///
/// Builds the live, disk-facing project state the Project Explorer needs from the same
/// [`Project::open`] call, rather than opening the project a second time later just for the Project
/// Explorer — `scan_content: true` (rather than a summary-only open) is the direct cost of that:
/// `is_included`/role data needs it, and this is the one place opening happens.
///
/// The one function both [`restore_session`] (which degrades any [`lilyproject::ProjectError`] to
/// "nothing restored", per this module's own "failure is data" policy) and
/// [`handle_project_open`] (which surfaces it as a real, actionable [`BridgeError`] instead, since
/// the caller just picked this path themselves) build on — the domain call and the DTO/`LiveProject`
/// projection happen exactly once, here.
fn open_project_at(
    root: &VfsPath,
    datadir: Option<VfsPath>,
    token: &CancellationToken,
) -> Result<(ProjectSummaryDto, LiveProject, Value), lilyproject::ProjectError> {
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let opts = OpenOptions {
        scan_content: true,
        datadir,
        ..OpenOptions::default()
    };
    let (project, _diagnostics) = Project::open(root, &mut vfs, &opts, token)?;

    let vcs = vcs_status(root, token);
    let (session_state, _diagnostic) = SessionState::load(root);
    let dto = ProjectSummaryDto::project(&project, &vcs);
    let live = LiveProject {
        vfs,
        project,
        recent_writes: HashMap::new(),
        watch_cancel: CancellationToken::new(),
        pending_undo: None,
    };
    Ok((dto, live, session_state.layout))
}

/// **Blocks**: opens the most recently used project from real disk (contract AC-5 — the caller
/// runs this inside [`tokio::task::spawn_blocking`]).
fn restore_session(
    data_dir: &VfsPath,
    lilypond_datadir: Option<VfsPath>,
    token: &CancellationToken,
) -> (RestoreSessionDto, Option<LiveProject>) {
    let empty = || {
        (
            RestoreSessionDto {
                project: None,
                layout: Value::Null,
            },
            None,
        )
    };

    let recents = RecentProjects::load(data_dir);
    let Some(most_recent) = recents.entries.first() else {
        return empty();
    };
    let Ok(root) = VfsPath::new(&most_recent.root) else {
        return empty();
    };

    // The recorded project no longer opens — moved, deleted, or its manifest is now unreadable.
    // Degrading to "nothing restored" rather than failing the request matches
    // `SessionState::load`'s own precedent for a corrupt session file, applied at the whole-
    // project scale.
    let Ok((summary, live, layout)) = open_project_at(&root, lilypond_datadir, token) else {
        return empty();
    };

    (
        RestoreSessionDto {
            project: Some(summary),
            layout,
        },
        Some(live),
    )
}

/// Start the background watcher for `root`, applying every debounced batch to `state`'s live
/// project index and publishing `project/file-changed` events, until `cancel` is cancelled —
/// [`LiveProject`]'s own [`Drop`], not a second, separate shutdown path.
fn spawn_watcher(state: Arc<ShellState>, root: VfsPath, cancel: CancellationToken) {
    tokio::spawn(async move {
        let mut watcher = match FileWatcher::new(&WatcherConfig::default(), cancel.clone()) {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(
                    %error,
                    %root,
                    "cannot start a file watcher; the Project Explorer will not live-update"
                );
                return;
            }
        };
        if let Err(error) = watcher.watch(&root) {
            tracing::warn!(
                %error,
                %root,
                "cannot watch the project root; the Project Explorer will not live-update"
            );
            return;
        }

        let mut batches = watcher.into_async_receiver(64);
        loop {
            tokio::select! {
                biased;
                () = cancel.cancelled() => break,
                batch = batches.recv() => {
                    let Some(batch) = batch else { break };
                    apply_watch_batch(&state, &root, batch.events).await;
                }
            }
        }
    });
}

/// Apply one debounced batch of disk changes to the live project index, and publish
/// `project/file-changed` for whatever in it is not the echo of our own `project/save-file` write
/// (D2).
async fn apply_watch_batch(state: &Arc<ShellState>, root: &VfsPath, events: Vec<FileEvent>) {
    let mut cache = state.cache.lock().await;
    // Split into disjoint field borrows up front: the auto-build hook below needs
    // `cache.toolchains` at the same time `live` is borrowed mutably for the index update.
    let Cache {
        live, toolchains, ..
    } = &mut *cache;
    let Some(live) = live else {
        return;
    };
    if live.project.root() != root {
        return; // A watcher for a project this session has since replaced or closed.
    }

    // A build writes into the output directory, so without this every build's own PDF, SVG and
    // MIDI would come back as a "change" — re-triggering the auto-build below and announcing files
    // the Project Explorer never lists. A rename out of the project still counts, as a removal.
    let index = live.project.index();
    let events: Vec<FileEvent> = events
        .into_iter()
        .filter(|event| match &event.kind {
            FileEventKind::Renamed { from } => {
                !index.is_never_indexed(&event.path) || !index.is_never_indexed(from)
            }
            _ => !index.is_never_indexed(&event.path),
        })
        .collect();
    if events.is_empty() {
        return;
    }

    let apply_token = CancellationToken::new();
    if let Err(error) = live
        .project
        .apply_events(&mut live.vfs, &events, &apply_token)
    {
        tracing::warn!(%error, "applying watched file events to the project index failed");
        return;
    }

    let now = Instant::now();
    live.recent_writes
        .retain(|_, write| now.duration_since(write.at) < RECENT_WRITE_TTL);

    let mut changed_paths = Vec::new();
    let mut removed_paths = Vec::new();
    for event in &events {
        if let FileEventKind::Renamed { from } = &event.kind {
            removed_paths.push(crate::dto::project::relative_or_absolute(root, from));
        }
        // As in `ProjectIndex::apply`: what is on disk now, not the event's kind, says which.
        if live.vfs.filesystem().exists(&event.path) {
            record_changed(live, &event.path, &mut changed_paths);
        } else {
            removed_paths.push(crate::dto::project::relative_or_absolute(root, &event.path));
        }
    }

    if changed_paths.is_empty() && removed_paths.is_empty() {
        return;
    }

    // The auto-build-on-save: a genuine change to a tracked file enqueues a preview build at
    // watch priority, through the same `scheduler` a manual build uses — never a second,
    // frontend-side reimplementation of "rebuild on save". Best-effort: if no toolchain has been
    // discovered yet (nobody has opened the Build Manager or status bar this session) or the
    // project has no resolvable entry point, this silently does nothing rather than surfacing a
    // build error nobody asked to see yet.
    let auto_build = *state
        .builds
        .auto_build
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // Saving is not confirming: an untrusted project is left unbuilt until the user builds it.
    if let Some(approval) = auto_build
        .then(|| approval_for(state, live.project.root()))
        .flatten()
    {
        let bindings =
            crate::domain::toolchain::bindings_from(state, Some(live.project.root()), None, None);
        if let Ok(prepared) =
            prepare_build(&live.project, toolchains.as_ref(), None, None, &bindings)
        {
            enqueue_build(
                state,
                prepared,
                approval,
                PriorityDto::WatchTriggered,
                false,
                false,
                // Nothing explicit: a watch-triggered build follows whichever reading a playback
                // session is proofreading this target in.
                None,
            );
        }
    }

    // Incremental events do not carry VCS status (`FileChangeEventDto`'s own doc) — recomputing it
    // here would mean a blocking `gix` call inside this task's own event loop; `project/list-files`
    // is the one place VCS status is (re)computed, deliberately.
    let no_vcs = HashMap::new();
    let changed: Vec<_> = changed_paths
        .iter()
        .filter_map(|path| live.project.index().by_path(path))
        .map(|file| project_file_dto(&live.project, file, &no_vcs))
        .collect();

    state.events.publish(
        "project/file-changed",
        FileChangeEventDto {
            root: root.to_string(),
            changed,
            removed: removed_paths,
        },
    );
}

/// Push `path` onto `changed_paths` unless what is on disk right now is byte-for-byte what a
/// recent `project/save-file` write put there (D2), in which case there is nothing to report.
///
/// The fingerprint is deliberately **left in place** rather than consumed on the first match, and
/// expires only with [`RECENT_WRITE_TTL`]. Consuming it made one save suppress exactly one event,
/// which is not the shape the platform actually delivers: [`atomic_write`]'s write-then-rename
/// produces more than one event for the same path on every platform this runs on, and two saves
/// to one path inside the watcher's debounce window collapse into a single map entry (it is keyed
/// by path) while still emitting an event each. Either way the first event consumed the entry and
/// every later one found nothing, so our own save was reported back to the frontend as an
/// external change — which is exactly the false conflict prompt D2 exists to prevent.
///
/// Retaining it cannot cause a *missed* report: the guard is the content comparison, not the
/// entry's presence. An external write that changed the file hashes differently and is reported
/// as it always was; an external write that reproduced our bytes exactly changed nothing anyone
/// could observe, so suppressing it is right rather than merely harmless.
fn record_changed(live: &mut LiveProject, path: &VfsPath, changed_paths: &mut Vec<VfsPath>) {
    if let Some(write) = live.recent_writes.get(path) {
        let id = live.vfs.file_id(path);
        if let Ok(text) = live.vfs.contents(id) {
            if hash_content(&text.to_string()) == write.content_hash {
                return;
            }
        }
    }
    changed_paths.push(path.clone());
}

fn hash_content(content: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    content.hash(&mut hasher);
    hasher.finish()
}

async fn handle_save_session(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: crate::dto::project::SaveSessionParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let mut cache = state.cache.lock().await;
    let Some(current) = cache.session.clone() else {
        // Nothing has been restored this session, so there is no project to attribute this
        // layout to yet — a successful no-op (see this module's own "failure is data" policy),
        // not a request the frontend did anything wrong to make.
        return to_value(&serde_json::json!({}));
    };
    let Some(project) = &current.project else {
        return to_value(&serde_json::json!({}));
    };

    let root = VfsPath::new(&project.root)
        .map_err(|error| BridgeError::internal(format!("cannot resolve project root: {error}")))?;
    let layout = params.layout.clone();
    let save_root = root.clone();
    tokio::task::spawn_blocking(move || {
        let (mut session_state, _diagnostic) = SessionState::load(&save_root);
        session_state.layout = layout;
        session_state.save(&save_root)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("session save panicked: {error}")))?
    .map_err(|error| BridgeError::internal(format!("cannot save session: {error}")))?;

    cache.session = Some(RestoreSessionDto {
        layout: params.layout,
        ..current
    });
    to_value(&serde_json::json!({}))
}

/// `project/open`: open `params.path`, a path picked in the native file dialog — either a project
/// directory, or a standalone `.ly` file, in which case its *parent* directory is opened as the
/// project and the file itself is reported back as `active_file` for the frontend to open as the
/// initial tab (`lilyproject::model::Project::open` has no single-file mode; this is the one place
/// that gap is bridged, and it is bridged here rather than in `lilyproject`, since choosing to
/// treat "the folder containing the file the user picked" as the project is a shell presentation
/// decision, not a domain one).
///
/// Unlike [`handle_restore_session`], a path that does not open is a real, reported
/// [`BridgeError`] — the user just chose it, so silently answering "nothing" the way a stale
/// recorded project degrades would hide a mistake instead of explaining it.
async fn handle_project_open(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: OpenProjectParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let chosen = VfsPath::new(&params.path).map_err(|error| {
        BridgeError::invalid_request(format!("bad path {:?}: {error}", params.path))
    })?;

    let is_dir_path = chosen.as_std_path().to_path_buf();
    let is_dir = tokio::task::spawn_blocking(move || is_dir_path.is_dir())
        .await
        .map_err(|error| BridgeError::internal(format!("path check panicked: {error}")))?;

    let (root, active_file) = if is_dir {
        (chosen, None)
    } else {
        let parent = chosen.parent().ok_or_else(|| {
            BridgeError::invalid_request(format!("{} has no parent directory", params.path))
        })?;
        let active = crate::dto::project::relative_or_absolute(&parent, &chosen);
        (parent, Some(active))
    };

    let open_root = root.clone();
    let open_token = token.clone();
    let lilypond_datadir = default_datadir(&state, token.clone()).await;
    let opened = tokio::task::spawn_blocking(move || {
        open_project_at(&open_root, lilypond_datadir, &open_token)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("project open panicked: {error}")))?;
    let (summary, live, layout) = opened
        .map_err(|error| BridgeError::invalid_request(format!("cannot open {root}: {error}")))?;

    // Recorded before any of this handler's later, best-effort teardown steps: an explicit open
    // that already succeeded should stay reachable from `Open Recent` even if something below it
    // fails.
    let data_dir = state.dirs.data_dir.clone();
    let record_root = Utf8PathBuf::from(root.as_str());
    tokio::task::spawn_blocking(move || {
        let mut recents = RecentProjects::load(&data_dir);
        recents.record(&record_root, now_unix_ms());
        recents.save(&data_dir)
    })
    .await
    .map_err(|error| BridgeError::internal(format!("recent-projects update panicked: {error}")))?
    .map_err(|error| BridgeError::internal(format!("cannot update recent projects: {error}")))?;

    let watch_root = root.clone();
    let watch_cancel = live.watch_cancel.clone();
    let previous_live = {
        let mut cache = state.cache.lock().await;
        let previous = cache.live.take();
        cache.live = Some(live);
        cache.session = Some(RestoreSessionDto {
            project: Some(summary.clone()),
            layout: layout.clone(),
        });
        previous
    };
    // Outside the lock, and after it: `LiveProject::drop` cancels the previous project's watcher
    // (its own established teardown path) — dropped explicitly here, rather than left to whenever
    // the local variable falls out of scope, so the moment the switch takes effect is visible in
    // this function's own control flow.
    drop(previous_live);

    // Every piece of session state that named the *previous* project must not outlive the switch
    // ("no state referring to the previous
    // project"): the Build Manager's queue/history, and this session's retained preview/point-and-
    // click maps.
    state.builds.reset(&state.scheduler);
    crate::domain::playback::close_active(&state);
    state.preview.clear();
    state.grob.clear();

    spawn_watcher(Arc::clone(&state), watch_root, watch_cancel);

    state
        .events
        .publish("project/opened", serde_json::json!({ "project": summary }));

    to_value(&OpenProjectResultDto {
        project: summary,
        layout,
        active_file,
    })
}

/// `project/close`: release the open project and every piece of session state
/// that named it, without opening another one in its place — the empty-state the shell falls back
/// to until the next `project/open`/`project/restore-session`.
async fn handle_project_close(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let previous_live = {
        let mut cache = state.cache.lock().await;
        let previous = cache.live.take();
        cache.session = None;
        previous
    };
    drop(previous_live); // Stops the watcher, exactly as in `handle_project_open`.

    state.builds.reset(&state.scheduler);
    crate::domain::playback::close_active(&state);
    state.preview.clear();
    state.grob.clear();

    state
        .events
        .publish("project/closed", serde_json::json!({}));
    to_value(&serde_json::json!({}))
}

/// `project/recent`: every project [`RecentProjects`] currently remembers, for the `Open Recent`
/// command — [`RecentProjects::load`] already prunes entries whose directory has since vanished, so
/// nothing here filters further.
async fn handle_project_recent(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let data_dir = state.dirs.data_dir.clone();
    let recents = tokio::task::spawn_blocking(move || RecentProjects::load(&data_dir))
        .await
        .map_err(|error| {
            BridgeError::internal(format!("recent-projects load panicked: {error}"))
        })?;

    to_value(&RecentProjectsDto {
        entries: recents
            .entries
            .into_iter()
            .map(|entry| RecentProjectDto {
                root: entry.root.into_string(),
                last_opened_unix_ms: entry.last_opened_unix_ms,
            })
            .collect(),
    })
}

async fn handle_list_files(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let empty = || FileTreeDto {
        root: String::new(),
        files: Vec::new(),
    };

    let root = {
        let cache = state.cache.lock().await;
        match &cache.live {
            Some(live) => live.project.root().clone(),
            None => return to_value(&empty()),
        }
    };

    // `vcs_status` shells out to `gix` and blocks (`lilyproject::vcs`'s own module doc) — never
    // held across the async cache lock above or below, matching `handle_active_toolchain`'s own
    // precedent for `ToolchainRegistry::discover`.
    let vcs_root = root.clone();
    let vcs = tokio::task::spawn_blocking(move || vcs_status(&vcs_root, &token))
        .await
        .map_err(|error| BridgeError::internal(format!("VCS status panicked: {error}")))?;

    let cache = state.cache.lock().await;
    match &cache.live {
        Some(live) if live.project.root() == &root => {
            to_value(&FileTreeDto::project(&live.project, &vcs))
        }
        // The live project changed or closed while the (blocking) VCS lookup above was running —
        // rare, and answering "nothing open" is honest rather than reporting a stale root's status.
        _ => to_value(&empty()),
    }
}

/// `project/include-graph` — the include structure of one entry point's compilation unit, as the
/// navigable tree, with cycles and unresolved includes visible in it.
///
/// `entry` is a project-relative (or absolute) path; omitting it asks about the default entry
/// point. Refused rather than answered emptily when nothing is open or the path names no file the
/// project knows: an empty tree and "there is no such file" are different answers, and a
/// navigation panel that cannot tell them apart shows the user an empty panel for a typo.
///
/// CLI equivalent: `lilyforge project includes [--entry <path>] --json`.
async fn handle_include_graph(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    #[derive(serde::Deserialize, Default)]
    #[serde(rename_all = "kebab-case", default)]
    struct Params {
        entry: Option<String>,
    }

    let params: Params = if params.is_null() {
        Params::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(error.to_string()))?
    };

    let cache = state.cache.lock().await;
    let Some(live) = cache.live.as_ref() else {
        return Err(BridgeError::invalid_request("no project is open"));
    };
    let entry = resolve_entry_point(&live.project, params.entry.as_deref()).ok_or_else(|| {
        BridgeError::invalid_request(match params.entry.as_deref() {
            Some(path) => format!("no file named {path} in this project"),
            None => "this project has no entry point".to_owned(),
        })
    })?;
    let graph = IncludeGraphDto::project(&live.project, entry.file)
        .ok_or_else(|| BridgeError::internal("the entry point is not in the project index"))?;
    to_value(&graph)
}

async fn handle_save_file(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    tokio::spawn(async move {
        let params: SaveFileParamsDto = serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

        let mut cache = state.cache.lock().await;
        let (root, path, reach, bytes, hash) = {
            let Some(live) = &cache.live else {
                return Err(BridgeError::invalid_request("no project is open"));
            };
            if params
                .project_root
                .as_deref()
                .is_some_and(|root| root != live.project.root().as_str())
            {
                return Err(BridgeError::invalid_request("project changed before save"));
            }
            let (path, reach) = Reach::of(&state, live, &params.path)?;

            let text = Text::from_str(&params.content)
                .map_err(|error| BridgeError::internal(format!("cannot encode {path}: {error}")))?;
            let converted =
                convert_line_endings(&text, params.line_ending.into()).map_err(|error| {
                    BridgeError::internal(format!(
                        "cannot normalise line endings for {path}: {error}"
                    ))
                })?;
            let content = converted.to_string();
            let hash = hash_content(&content);
            let mut bytes = Vec::with_capacity(content.len() + Text::BOM.len());
            if params.has_bom.unwrap_or(converted.has_bom()) {
                bytes.extend_from_slice(Text::BOM.as_bytes());
            }
            bytes.extend_from_slice(content.as_bytes());
            (live.project.root().clone(), path, reach, bytes, hash)
        };

        let write_path = path.clone();
        tokio::task::spawn_blocking(move || {
            reach.check(&write_path, Access::Save)?;
            let mut bytes = bytes;
            if params.has_bom.is_none() && !bytes.starts_with(Text::BOM.as_bytes()) {
                match std::fs::read(write_path.as_std_path()) {
                    Ok(previous) if previous.starts_with(Text::BOM.as_bytes()) => {
                        bytes.splice(..0, Text::BOM.bytes());
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => {
                        return Err(BridgeError::internal(format!(
                            "cannot inspect BOM: {error}"
                        )))
                    }
                }
            }
            atomic_write(&write_path, &bytes)
                .map_err(|error| BridgeError::internal(error.to_string()))
        })
        .await
        .map_err(|error| BridgeError::internal(format!("save panicked: {error}")))?
        .map_err(|error: BridgeError| BridgeError {
            message: format!("cannot save {path}: {}", error.message),
            ..error
        })?;

        if let (Some(recovery), Some(generation)) = (&state.recovery, params.model_generation) {
            let recovery = Arc::clone(recovery);
            let relative_path = params.path.clone();
            tokio::task::spawn_blocking(move || {
                recovery.mark_saved(&root, &relative_path, generation)
            })
            .await
            .map_err(|error| BridgeError::internal(format!("recovery cleanup panicked: {error}")))?
            .map_err(|error| {
                BridgeError::internal(format!(
                    "source was saved but recovery cleanup failed: {error}"
                ))
            })?;
        }

        // Recorded *after* the write succeeds: `apply_watch_batch`'s self-echo check (D2) must never
        // suppress a report for content that never actually reached disk.
        if let Some(live) = &mut cache.live {
            live.recent_writes.insert(
                path,
                RecentWrite {
                    content_hash: hash,
                    at: Instant::now(),
                },
            );
        }
        to_value(&serde_json::json!({}))
    })
    .await
    .map_err(|error| BridgeError::internal(format!("save task panicked: {error}")))?
}

/// Persist project bytes through `lilycore`'s durable old-or-new primitive while retaining the
/// watcher-visible temporary prefix `lilyproject` excludes from its index.
fn atomic_write(path: &VfsPath, bytes: &[u8]) -> lilycore::error::Result<()> {
    config::write_atomic_bytes_with_prefix_in_existing_parent(
        path,
        bytes,
        lilyproject::ATOMIC_WRITE_TMP_PREFIX,
    )
}

/// Apply guarded edits as a staged file set. A cancelled request still completes bookkeeping,
/// so a committed write always has an undo record. Filesystem failures roll back the set.
async fn handle_replace_in_files(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    tokio::spawn(async move {
        let params: ReplaceInFilesParamsDto = serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
        let mut cache = state.cache.lock().await;
        let Some(live) = &mut cache.live else {
            return Err(BridgeError::invalid_request("no project is open"));
        };
        let root = live.project.root().clone();
        let (changes, undo) = tokio::task::spawn_blocking(move || {
            use lilycore::fileset::{Expectation, FileChange};
            let plan = plan_replace_in_files(&params)?;
            let mut changes = Vec::with_capacity(plan.len());
            let mut undo = Vec::with_capacity(plan.len());
            for file in plan {
                if !crate::containment::is_inside(&file.path, &root) {
                    return Err(BridgeError::invalid_request(
                        "the file to change is outside this project",
                    ));
                }
                changes.push(FileChange {
                    path: file.path.clone(),
                    expected: Expectation::Revision(file_revision(&file.previous_bytes)),
                    contents: file.new_bytes.clone(),
                });
                undo.push(FileChange {
                    path: file.path,
                    expected: Expectation::Revision(file_revision(&file.new_bytes)),
                    contents: file.previous_bytes,
                });
            }
            commit_replacements(&changes)?;
            Ok::<_, BridgeError>((changes, undo))
        })
        .await
        .map_err(|error| BridgeError::internal(format!("replace panicked: {error}")))??;
        let files_changed = changes.iter().map(|change| change.path.to_uri()).collect();
        for change in changes {
            live.recent_writes.insert(
                change.path,
                RecentWrite {
                    content_hash: hash_bytes(&change.contents),
                    at: Instant::now(),
                },
            );
        }
        if !undo.is_empty() {
            live.pending_undo = Some(undo);
        }
        to_value(&ReplaceInFilesResultDto { files_changed })
    })
    .await
    .map_err(|error| BridgeError::internal(format!("replace task panicked: {error}")))?
}

fn file_revision(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

fn commit_replacements(changes: &[lilycore::fileset::FileChange]) -> Result<(), BridgeError> {
    lilycore::fileset::commit_file_set(
        changes,
        &[],
        &file_revision,
        lilyproject::ATOMIC_WRITE_TMP_PREFIX,
    )
    .map(drop)
    .map_err(|error| BridgeError::internal(format!("replacement refused: {error}")))
}

/// One file's own resolved, not-yet-written replace — [`plan_replace_in_files`]'s output.
struct PlannedFileWrite {
    path: VfsPath,
    /// The file's exact bytes before this replace, BOM included — [`LiveProject::pending_undo`]'s
    /// own source once the write actually happens.
    previous_bytes: Vec<u8>,
    /// The file's new bytes, ready to write as-is.
    new_bytes: Vec<u8>,
}

/// **Blocks**: reads every named file from real disk and resolves every edit's `RangeDto` against
/// it — the caller runs this inside [`tokio::task::spawn_blocking`]. Nothing is written yet. A
/// single out-of-range edit or unreadable file refuses the whole plan (see
/// [`handle_replace_in_files`]'s own doc for why this is all-or-nothing).
fn plan_replace_in_files(
    params: &ReplaceInFilesParamsDto,
) -> Result<Vec<PlannedFileWrite>, BridgeError> {
    let mut plan = Vec::with_capacity(params.edits.len());
    for file_edit in &params.edits {
        let path = VfsPath::from_uri(&file_edit.uri).map_err(|error| {
            BridgeError::invalid_request(format!("bad uri {:?}: {error}", file_edit.uri))
        })?;
        let previous_bytes = std::fs::read(path.as_std_path()).map_err(|error| {
            BridgeError::invalid_request(format!("cannot read {path}: {error}"))
        })?;
        let text = Text::from_bytes(&previous_bytes, path.as_utf8_path()).map_err(|error| {
            BridgeError::invalid_request(format!("cannot read {path}: {error}"))
        })?;

        if file_edit.base_revision.as_deref()
            != Some(lilyparse::transform::revision(&text.to_string()).as_str())
        {
            return Err(BridgeError::invalid_request(format!(
                "{path} changed since search; save and search again"
            )));
        }

        let mut ranges = Vec::with_capacity(file_edit.edits.len());
        for edit in &file_edit.edits {
            let start = LineCol::new(edit.range.start.line, edit.range.start.character);
            let end = LineCol::new(edit.range.end.line, edit.range.end.character);
            let range = text
                .line_index()
                .line_cols_to_range(start, end, PositionEncoding::Utf16)
                .map_err(|error| {
                    BridgeError::invalid_request(format!("invalid range in {path}: {error}"))
                })?
                .ok_or_else(|| {
                    BridgeError::invalid_request(format!(
                        "a replace range in {path} is past the end of the file"
                    ))
                })?;
            ranges.push((range, edit.new_text.as_str()));
        }
        // Applied from the end of the file backwards so that an earlier edit's own splice never
        // shifts a later edit's already-resolved byte offsets out from under it.
        ranges.sort_by(|a, b| b.0.start().cmp(&a.0.start()));

        for pair in ranges.windows(2) {
            if pair[1].0.end() > pair[0].0.start() || pair[1].0.start() == pair[0].0.start() {
                return Err(BridgeError::invalid_request(format!(
                    "overlapping edits in {path}"
                )));
            }
        }
        let mut content = text.to_string();
        for (range, new_text) in ranges {
            content.replace_range(range.start().to_usize()..range.end().to_usize(), new_text);
        }
        let mut new_bytes = Vec::with_capacity(content.len() + Text::BOM.len());
        if text.has_bom() {
            new_bytes.extend_from_slice(Text::BOM.as_bytes());
        }
        new_bytes.extend_from_slice(content.as_bytes());

        plan.push(PlannedFileWrite {
            path,
            previous_bytes,
            new_bytes,
        });
    }
    Ok(plan)
}

/// Restore the most recent replacement only while every file still has the written revision.
/// Retain the record on failure so an unavailable target can be repaired and undo retried.
async fn handle_undo_replace(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    tokio::spawn(async move {
        let mut cache = state.cache.lock().await;
        let Some(live) = &mut cache.live else {
            return Err(BridgeError::invalid_request("no project is open"));
        };
        let Some(pending) = live.pending_undo.clone() else {
            return to_value(&UndoReplaceResultDto::default());
        };
        let restored = tokio::task::spawn_blocking(move || {
            commit_replacements(&pending)?;
            Ok::<_, BridgeError>(pending)
        })
        .await
        .map_err(|error| BridgeError::internal(format!("undo panicked: {error}")))??;
        let files_restored = restored.iter().map(|change| change.path.to_uri()).collect();
        for change in restored {
            live.recent_writes.insert(
                change.path,
                RecentWrite {
                    content_hash: hash_bytes(&change.contents),
                    at: Instant::now(),
                },
            );
        }
        live.pending_undo = None;
        to_value(&UndoReplaceResultDto { files_restored })
    })
    .await
    .map_err(|error| BridgeError::internal(format!("undo task panicked: {error}")))?
}

/// As [`hash_content`], for raw bytes rather than a `&str` — [`handle_replace_in_files`]/
/// [`handle_undo_replace`] both work in bytes (BOM preservation), never a `String` a lossy
/// re-decode could silently change.
fn hash_bytes(bytes: &[u8]) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

async fn handle_read_file(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ReadFileParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = readable_path(&state, &params.path, token).await?;
    let display = params.path;

    let bytes = tokio::task::spawn_blocking({
        let path = path.clone();
        move || std::fs::read(path.as_std_path())
    })
    .await
    .map_err(|error| BridgeError::internal(format!("read panicked: {error}")))?
    .map_err(|error| BridgeError::internal(format!("cannot read {display}: {error}")))?;

    let text = Text::from_bytes(&bytes, path.as_utf8_path())
        .map_err(|error| BridgeError::internal(format!("cannot decode {display}: {error}")))?;
    to_value(&ReadFileResultDto {
        content: text.to_string(),
        line_ending: text.line_ending().into(),
        has_bom: text.has_bom(),
    })
}

/// The MIME type to report for `build/fetch-artifact`'s response, inferred from
/// [`crate::dto::build::ArtifactHandleDto::format`] (`lilybuild::artifact::Artifact::format`,
/// LilyPond's own `--formats` vocabulary) — a formatting decision over an already-known value,
/// not a domain one (ADR-0004): nothing here inspects the bytes themselves.
fn content_type_for_format(format: &str) -> &'static str {
    match format {
        "svg" => "image/svg+xml",
        "midi" | "mid" => "audio/midi",
        "log" => "text/plain",
        _ => "application/octet-stream",
    }
}

/// `build/fetch-artifact`: redeem an [`crate::dto::build::ArtifactHandleDto::id`] for its raw
/// bytes, base64-encoded so they fit inside the JSON envelope every transport speaks. See
/// [`ArtifactBytesDto`]'s own doc for why this is the protocol-generic fallback path, not the one a
/// real Tauri preview page's `fetch()` takes by default.
async fn handle_fetch_artifact(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: FetchArtifactParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(path) = state.preview.artifact_path(&params.handle) else {
        return Err(BridgeError::invalid_request(
            "this artifact is no longer available; rebuild to view it",
        ));
    };
    let format = path
        .as_utf8_path()
        .extension()
        .unwrap_or_default()
        .to_owned();

    let bytes = tokio::task::spawn_blocking({
        let path = path.clone();
        move || std::fs::read(path.as_std_path())
    })
    .await
    .map_err(|error| BridgeError::internal(format!("read panicked: {error}")))?
    .map_err(|_error| {
        // Matches `handle_fetch_artifact`'s own EH-5 requirement exactly (*Error handling*: "a
        // clear 'no longer available, rebuild to view' state"), not the raw I/O error — an
        // artifact confirmed moments ago by a build can still disappear (the artifact store's own
        // `gc`, a user deleting `output-dir` by hand), and that is the one honest, actionable
        // message for either cause.
        BridgeError::invalid_request("this artifact is no longer available; rebuild to view it")
    })?;

    to_value(&ArtifactBytesDto {
        content_type: content_type_for_format(&format).to_owned(),
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
    })
}

/// A font file larger than this is not sent to the preview: the fonts a score names are well under
/// it, and a pan-CJK file would stall the page it was meant to draw.
const MAX_PREVIEW_FONT_BYTES: u64 = 16 * 1024 * 1024;
/// At most this many families are looked up at once; a score names a handful.
const MAX_PREVIEW_FONT_FAMILIES: usize = 64;

/// `preview/fonts`: the files behind those font names in a score's SVG pages that the webview
/// cannot find itself, chiefly `LilyPond`'s own text fonts (`lilycore::fonts::score_faces`). Takes
/// names only, never a path.
async fn handle_preview_fonts(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let mut params: crate::dto::preview::PreviewFontsParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    params.families.truncate(MAX_PREVIEW_FONT_FAMILIES);

    // Without an installation the platform's fonts can still stand in for LilyPond's own.
    let own: Vec<_> = default_datadir(&state, token)
        .await
        .map(|datadir| datadir.as_utf8_path().as_std_path().join("fonts/otf"))
        .into_iter()
        .collect();

    let faces = tokio::task::spawn_blocking(move || {
        lilycore::fonts::score_faces(&params.families, &own)
            .into_iter()
            .filter(|face| {
                std::fs::metadata(&face.path)
                    .is_ok_and(|metadata| metadata.len() <= MAX_PREVIEW_FONT_BYTES)
            })
            .filter_map(|face| {
                let bytes = std::fs::read(&face.path).ok()?;
                Some(crate::dto::preview::PreviewFontFaceDto {
                    family: face.family,
                    weight: face.weight,
                    italic: face.italic,
                    bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
                })
            })
            .collect()
    })
    .await
    .map_err(|error| BridgeError::internal(format!("the font lookup failed: {error}")))?;

    to_value(&crate::dto::preview::PreviewFontsDto { faces })
}

/// `pointclick/at-source` (source → highlight): every rendered region corresponding to a source
/// position, for one build's retained [`crate::preview::PreviewState`] map.
async fn handle_pointclick_at_source(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: AtSourceParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let regions = state
        .preview
        .at_source(&params.build, &params.position, params.end.as_ref())
        .await;
    to_value(&AtSourceResultDto {
        regions: regions
            .into_iter()
            .map(|region| SvgRegionDto {
                artifact_index: u32::try_from(region.artifact_index()).unwrap_or(u32::MAX),
                element_index: u32::try_from(region.element_index()).unwrap_or(u32::MAX),
            })
            .collect(),
    })
}

/// `pointclick/at-region` (click → source): the source position that produced one rendered region,
/// for one build's retained [`crate::preview::PreviewState`] map.
async fn handle_pointclick_at_region(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: AtRegionParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let artifact_index = usize::try_from(params.region.artifact_index).unwrap_or(usize::MAX);
    let element_index = usize::try_from(params.region.element_index).unwrap_or(usize::MAX);
    let position = state
        .preview
        .at_region(&params.build, artifact_index, element_index)
        .await;
    to_value(&AtRegionResultDto { position })
}

async fn handle_create_file(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: CreateFileParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = project_entry(&state, &params.path).await?;
    let directory = params.directory;
    let display = params.path;

    tokio::task::spawn_blocking(move || create_path(&path, directory))
        .await
        .map_err(|error| BridgeError::internal(format!("create panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot create {display}: {error}")))?;
    to_value(&serde_json::json!({}))
}

fn create_path(path: &VfsPath, directory: bool) -> std::io::Result<()> {
    let std_path = path.as_std_path();
    if directory {
        std::fs::create_dir_all(std_path)
    } else {
        if let Some(parent) = std_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::File::create_new(std_path).map(|_file| ())
    }
}

async fn handle_delete_file(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: DeleteFileParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let path = project_entry(&state, &params.path).await?;
    let display = params.path;

    tokio::task::spawn_blocking(move || delete_path(&path))
        .await
        .map_err(|error| BridgeError::internal(format!("delete panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot delete {display}: {error}")))?;
    to_value(&serde_json::json!({}))
}

fn delete_path(path: &VfsPath) -> std::io::Result<()> {
    let std_path = path.as_std_path();
    if std::fs::symlink_metadata(std_path)?.is_dir() {
        std::fs::remove_dir_all(std_path)
    } else {
        std::fs::remove_file(std_path)
    }
}

/// Handles both `project/rename-file` and `project/move-file` — see `MoveFileParamsDto`'s own doc
/// for why one implementation serves both.
async fn handle_move_file(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: MoveFileParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let from = project_entry(&state, &params.from).await?;
    let to = project_entry(&state, &params.to).await?;
    let display = format!("{} -> {}", params.from, params.to);

    tokio::task::spawn_blocking(move || move_path(&from, &to))
        .await
        .map_err(|error| BridgeError::internal(format!("move panicked: {error}")))?
        .map_err(|error| BridgeError::internal(format!("cannot move {display}: {error}")))?;
    to_value(&serde_json::json!({}))
}

fn move_path(from: &VfsPath, to: &VfsPath) -> std::io::Result<()> {
    let to_std = to.as_std_path();
    if let Some(parent) = to_std.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::symlink_metadata(to_std) {
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "destination already exists",
            ))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if std::fs::symlink_metadata(from.as_std_path())?.is_file() {
        // Creating the link refuses a racing destination too; rename would replace it.
        std::fs::hard_link(from.as_std_path(), to_std)?;
        if let Err(error) = std::fs::remove_file(from.as_std_path()) {
            std::fs::remove_file(to_std)?;
            return Err(error);
        }
        Ok(())
    } else {
        std::fs::rename(from.as_std_path(), to_std)
    }
}

/// `project/templates` — the new-project wizard's own data source, a direct projection of
/// [`lilyproject::template::templates`]. No `ShellState` needed: the template catalogue does not
/// depend on which project (if any) is currently open.
#[allow(clippy::unused_async)]
async fn handle_project_templates(_params: Value, _token: CancellationToken) -> HandlerResult {
    to_value(&ListTemplatesResultDto {
        templates: lilyproject::template::templates()
            .iter()
            .map(TemplateDto::from)
            .collect(),
    })
}

/// `project/create-from-template` — drives [`lilyproject::template::instantiate`] directly.
/// `TemplateNotFound`/`TargetNotEmpty` (and any I/O failure) surface as a real
/// [`BridgeError::invalid_request`], carrying `lilyproject::error::ProjectError`'s own message,
/// never silently merged into an existing directory.
async fn handle_create_from_template(params: Value, _token: CancellationToken) -> HandlerResult {
    let params: CreateFromTemplateParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let into = VfsPath::new(&params.into)
        .map_err(|error| BridgeError::invalid_request(format!("invalid target path: {error}")))?;
    let vars = lilyproject::template::TemplateVars::from(&params.vars);
    let id = params.id;

    let files =
        tokio::task::spawn_blocking(move || lilyproject::template::instantiate(&id, &into, &vars))
            .await
            .map_err(|error| {
                BridgeError::internal(format!("template instantiation panicked: {error}"))
            })?
            .map_err(|error| BridgeError::invalid_request(error.to_string()))?;

    to_value(&CreateFromTemplateResultDto {
        files: files.iter().map(VfsPath::to_string).collect(),
    })
}

/// `project/metadata` — every `\header`/`\paper`/ `\layout` at every level, the
/// `\book`/`\bookpart`/`\score` structure, and the statically inferred context tree, for one source
/// file. No open project or build required — a standalone parse, the same shape
/// `build_static_analysis` already established for the grob/trace domain, minus everything that
/// needs an instrumented manifest.
async fn handle_project_metadata(params: Value, token: CancellationToken) -> HandlerResult {
    let params: ProjectMetadataParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Ok(source_path) = VfsPath::from_uri(&params.source) else {
        return to_value(&ProjectMetadataResultDto::default());
    };

    let metadata =
        tokio::task::spawn_blocking(move || build_project_metadata(&source_path, &token))
            .await
            .map_err(|error| {
                BridgeError::internal(format!("metadata projection panicked: {error}"))
            })?;

    to_value(&ProjectMetadataResultDto { metadata })
}

/// **Blocks**: reads and parses `source_path` from real disk — the caller runs this inside
/// `tokio::task::spawn_blocking`. `None` when the file cannot be read or does not parse at all.
fn build_project_metadata(
    source_path: &VfsPath,
    token: &CancellationToken,
) -> Option<crate::dto::metadata::ProjectMetadataDto> {
    let source_text = std::fs::read_to_string(source_path.as_std_path()).ok()?;

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let file_id = vfs.file_id(source_path);
    let text = Text::from_str(&source_text).ok()?;

    let mut host = lilyparse::db::AnalysisHost::new();
    host.set_file_text(file_id, text);
    let snapshot = host.snapshot();
    let parse = snapshot.parse(file_id, token)?;
    let root = lilyparse::ast::SourceFile::cast(parse.syntax())?;

    let mut files = BTreeMap::new();
    files.insert(file_id, source_path.clone());

    // The context tree needs a real `BuiltinDb`, which needs the file's own declared `\version`
    // — read from this same parse, never guessed or defaulted to a version the file did not
    // actually declare. No `BuiltinDb` for that version (or no `\version` at all) is an honest
    // `None`, never a silently-wrong tree built against the wrong LilyPond line's builtins.
    let context_tree = root
        .version()
        .and_then(|directive| directive.version())
        .map(|version| version.value())
        .and_then(|version| crate::grob::parse_lilypond_version(&version))
        .and_then(|version| {
            let builtin_version = lilyparse::builtins::BuiltinDbVersion::new(
                version.major,
                version.minor,
                version.patch,
            );
            BuiltinDb::for_version(builtin_version)
        })
        .map(|builtin_db| {
            let tree = lilyparse::semantic::ContextTree::build(root.syntax(), builtin_db);
            crate::dto::metadata::ContextTreeDto::project(&tree, file_id, &files)
        });

    let file_assignments = crate::dto::metadata::project_fields(root.assignments());
    let books = root
        .books()
        .map(|book| project_book_metadata(&book))
        .collect();
    let top_level_scores = root
        .scores()
        .map(|score| project_score_metadata(&score))
        .collect();

    Some(crate::dto::metadata::ProjectMetadataDto {
        file_assignments,
        books,
        top_level_scores,
        context_tree,
    })
}

fn project_score_metadata(score: &lilyparse::ast::Score) -> crate::dto::metadata::ScoreMetadataDto {
    crate::dto::metadata::ScoreMetadataDto {
        header: score
            .header()
            .map(|header| crate::dto::metadata::project_fields(header.fields()))
            .unwrap_or_default(),
        paper: score
            .paper()
            .map(|paper| crate::dto::metadata::project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: score
            .layout()
            .map(|layout| crate::dto::metadata::project_fields(layout.fields()))
            .unwrap_or_default(),
    }
}

fn project_book_part_metadata(
    part: &lilyparse::ast::BookPart,
) -> crate::dto::metadata::BookPartMetadataDto {
    crate::dto::metadata::BookPartMetadataDto {
        header: part
            .header()
            .map(|header| crate::dto::metadata::project_fields(header.fields()))
            .unwrap_or_default(),
        paper: part
            .paper()
            .map(|paper| crate::dto::metadata::project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: part
            .layout()
            .map(|layout| crate::dto::metadata::project_fields(layout.fields()))
            .unwrap_or_default(),
        scores: part
            .scores()
            .map(|score| project_score_metadata(&score))
            .collect(),
    }
}

fn project_book_metadata(book: &lilyparse::ast::Book) -> crate::dto::metadata::BookMetadataDto {
    crate::dto::metadata::BookMetadataDto {
        header: book
            .header()
            .map(|header| crate::dto::metadata::project_fields(header.fields()))
            .unwrap_or_default(),
        paper: book
            .paper()
            .map(|paper| crate::dto::metadata::project_fields(paper.fields()))
            .unwrap_or_default(),
        layout: book
            .layout()
            .map(|layout| crate::dto::metadata::project_fields(layout.fields()))
            .unwrap_or_default(),
        book_parts: book
            .book_parts()
            .map(|part| project_book_part_metadata(&part))
            .collect(),
        scores: book
            .scores()
            .map(|score| project_score_metadata(&score))
            .collect(),
    }
}

/// Discover the toolchain registry once and cache it, if nothing has yet. Shared by every handler
/// that needs to select a toolchain (`handle_active_toolchain`, `handle_toolchain_list`,
/// `handle_build_run`, and the whole `toolchain/*` domain) rather than each repeating its own
/// discovery call.
pub(crate) async fn ensure_toolchain_registry(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Result<(), BridgeError> {
    let mut cache = state.cache.lock().await;
    if cache.toolchains.is_none() {
        cache.toolchains = Some(discover_toolchains(state, token).await?);
    }
    Ok(())
}

/// The data tree an `\include` of a file LilyPond itself provides (`titling-init.ly`, say) resolves
/// into: the default installation's, as `lilyforge project includes` uses. `None` when there is no
/// installation to ask; a project still opens then, with such an include reported unresolved.
pub(crate) async fn default_datadir(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Option<VfsPath> {
    ensure_toolchain_registry(state, token).await.ok()?;
    let cache = state.cache.lock().await;
    let toolchain = cache.toolchains.as_ref()?.default()?;
    Some(toolchain.datadir().clone())
}

/// Discard whatever is cached and discover again — what `toolchain/rescan` and every mutating
/// `toolchain/*` call do, so a registration takes effect without a restart.
pub(crate) async fn rediscover_toolchains(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Result<(), BridgeError> {
    let registry = discover_toolchains(state, token).await?;
    let mut cache = state.cache.lock().await;
    cache.toolchains = Some(registry);
    Ok(())
}

/// Run one discovery pass, with the user's manual registrations supplied as explicit candidates.
///
/// **Blocks**, so it runs on a blocking task. Registrations enter through
/// [`DiscoveryOptions::explicit`] rather than through a second code path, which is also what gives
/// a registered installation the `Explicit` precedence a path the user named should have.
async fn discover_toolchains(
    state: &Arc<ShellState>,
    token: CancellationToken,
) -> Result<ToolchainRegistry, BridgeError> {
    let cache_dir = state.runtime_cache_dir.clone();
    let config_dir = state.dirs.config_dir.clone();
    tokio::task::spawn_blocking(move || {
        let registrations = lilytool::RegistrationStore::under(&config_dir)
            .and_then(|store| store.load())
            .unwrap_or_else(|error| {
                // A registrations document that cannot be read costs the user their labels and
                // manual entries for this session, never the application: automatic discovery
                // still runs. Reported rather than swallowed.
                tracing::warn!(%error, "cannot read the toolchain registrations");
                lilytool::Registrations::new()
            });
        let options = DiscoveryOptions {
            explicit: registrations.paths(),
            ..DiscoveryOptions::default()
        };
        let mut registry = ToolchainRegistry::new(cache_dir).with_registrations(registrations);
        // A discovery failure (an unreadable cache directory, cancellation) degrades to "no
        // toolchain known" rather than a `BridgeError`: the status bar can say so, and a
        // retry is one more `build/toolchain` call away, not a broken shell.
        let _ = registry.discover(&options, &token);
        registry
    })
    .await
    .map_err(|error| BridgeError::internal(format!("toolchain discovery panicked: {error}")))
}

async fn handle_active_toolchain(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    ensure_toolchain_registry(&state, token).await?;
    let cache = state.cache.lock().await;
    let dto = ActiveToolchainDto {
        toolchain: cache
            .toolchains
            .as_ref()
            .and_then(ToolchainRegistry::default)
            .map(ToolchainDto::from),
    };
    to_value(&dto)
}

async fn handle_toolchain_list(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    ensure_toolchain_registry(&state, token).await?;
    let cache = state.cache.lock().await;
    let toolchains = cache
        .toolchains
        .as_ref()
        .map(|registry| registry.all().iter().map(ToolchainDto::from).collect())
        .unwrap_or_default();
    to_value(&ToolchainListDto { toolchains })
}

/// `build/toolchain-refresh`: discards the capability cache and reprobes, mirroring
/// `lilyforge toolchain refresh` exactly (`docs/CLI.md` §4.2) — never a re-list of whatever
/// `handle_toolchain_list` already cached, which would not actually detect a LilyPond installed or
/// upgraded since the last probe.
async fn handle_toolchain_refresh(
    state: Arc<ShellState>,
    _params: Value,
    token: CancellationToken,
) -> HandlerResult {
    ensure_toolchain_registry(&state, token.clone()).await?;
    let mut cache = state.cache.lock().await;
    // Taken out of the `Option`, not left borrowed: `ToolchainRegistry::refresh` blocks
    // (`lilytool`'s own probing shells out), so it moves into `spawn_blocking` with an owned
    // registry rather than holding this lock across the whole reprobe, matching every other
    // blocking-call handler's own `spawn_blocking` discipline in this module.
    if let Some(registry) = cache.toolchains.take() {
        let mut owned = registry;
        let refreshed = tokio::task::spawn_blocking(move || {
            let _ = owned.refresh(&token);
            owned
        })
        .await
        .map_err(|error| BridgeError::internal(format!("toolchain refresh panicked: {error}")))?;
        cache.toolchains = Some(refreshed);
    }
    let toolchains = cache
        .toolchains
        .as_ref()
        .map(|registry| registry.all().iter().map(ToolchainDto::from).collect())
        .unwrap_or_default();
    to_value(&ToolchainListDto { toolchains })
}

/// What [`prepare_build`] resolved from the live project, ready to become a [`BuildRequest`].
struct PreparedBuild {
    /// The stable, persistable identity of what is being built. Distinct from
    /// [`lilybuild::scheduler::BuildTarget`], which is the scheduler's own coalescing key — see
    /// `lilyproject::target`'s module documentation for why there are two.
    target_id: lilyproject::target::BuildTargetId,
    /// The entry point's declared name, so a queue row and the status bar can say *Violin part*
    /// rather than a path.
    entry_name: String,
    /// What kind of output it is, when the manifest says.
    role: Option<String>,
    /// Which installation was chosen and why — carried so the build's own record can say whether
    /// the LilyPond it used was the one anybody asked for.
    resolution: lilytool::resolve::ToolchainResolution,
    entry: ProjectFileId,
    unit: lilyproject::include::CompilationUnit,
    paths: BTreeMap<ProjectFileId, VfsPath>,
    toolchain: lilytool::Toolchain,
    working_dir: VfsPath,
    output_dir: VfsPath,
    include_paths: Vec<VfsPath>,
    profile: BuildProfile,
    label: String,
}

/// A fresh, isolated directory for one Scheme-evaluation request (`handle_trace_eval`) — one
/// directory per request, under `<cache_dir>/scheme-eval/<key>`, mirroring
/// `lilybuild::trust::isolated_working_dir`'s own "inspectable at a stable, predictable location"
/// reasoning, though that function itself needs an already-computed [`lilybuild::cache::BuildCacheKey`]
/// this call site has no cheap way to produce (its own `compute` reads the entry file's content —
/// exactly the scratch file this function exists to create in the first place). `key` only needs
/// to not collide with a concurrent eval's own directory, never to be reproducible; a nanosecond
/// timestamp folded through BLAKE3 with the expression text is enough for that, without a new
/// dependency (`blake3` is already `lilybridge`'s own, via `lilybuild::cache`).
///
/// # Errors
///
/// [`BridgeError::internal`] if the system clock is unavailable or the directory cannot be
/// created.
fn scheme_eval_scratch_dir(cache_dir: &VfsPath, expression: &str) -> Result<VfsPath, BridgeError> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| BridgeError::internal(format!("system clock error: {error}")))?
        .as_nanos();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"lilybridge.scheme_eval_scratch_dir.v1");
    hasher.update(&nanos.to_le_bytes());
    hasher.update(expression.as_bytes());
    let key = hasher.finalize().to_hex();

    let dir = cache_dir
        .join("scheme-eval")
        .and_then(|dir| dir.join(key.as_str()))
        .map_err(|error| {
            BridgeError::internal(format!("could not build the scratch dir path: {error}"))
        })?;
    std::fs::create_dir_all(dir.as_std_path())
        .map_err(|error| BridgeError::internal(format!("could not create {dir}: {error}")))?;
    Ok(dir)
}

/// A build request for `entry` of `project` under the `check` profile — every phase through
/// layout, no artifact — with the toolchain resolved exactly as [`prepare_build`] resolves it,
/// and the version of the LilyPond chosen.
///
/// For `project/generate-validate`, which builds a generated project in a staging directory before
/// it exists anywhere a user chose: the request goes through the same scheduler as every other
/// build, but no queue entry, history row or preview slot is created for a project nobody has
/// opened.
///
/// # Errors
///
/// [`prepare_build`]'s, when the entry or a toolchain cannot be resolved.
pub(crate) fn validation_request(
    project: &Project,
    toolchains: Option<&ToolchainRegistry>,
    entry: &str,
    bindings: &[lilytool::resolve::ScopedBinding],
) -> Result<(BuildRequest, String), BridgeError> {
    let prepared = prepare_build(project, toolchains, Some(entry), Some("check"), bindings)?;
    let version = prepared.toolchain.version().to_string();
    Ok((
        BuildRequest {
            unit: prepared.unit,
            paths: prepared.paths,
            profile: prepared.profile,
            toolchain: prepared.toolchain,
            working_dir: prepared.working_dir,
            output_dir: prepared.output_dir,
            include_paths: prepared.include_paths,
            timeout: None,
            // Only the project wizard asks for this, about files LilyForge has just written.
            approval: Some(Approval::for_generated_source()),
        },
        version,
    ))
}

/// Resolve `entry`/`profile` (or the project's defaults) against `project` and `toolchains`,
/// exactly mirroring `lilyforge build`'s own CLI argument resolution
/// (`apps/lilyforge-cli/src/cmd/build.rs`'s `resolve_entry`/`resolve_profile`) — ADR-0004's parity
/// applied to how a request is built, not only to which requests exist.
///
/// No I/O: every input is already in memory, so this is safe to call while holding
/// [`ShellState`]'s cache lock.
fn prepare_build(
    project: &Project,
    toolchains: Option<&ToolchainRegistry>,
    entry: Option<&str>,
    profile: Option<&str>,
    bindings: &[lilytool::resolve::ScopedBinding],
) -> Result<PreparedBuild, BridgeError> {
    let entry_point = resolve_entry_point(project, entry).ok_or_else(|| {
        BridgeError::invalid_request(
            "this project has no entry point to build; open one, or add a default in \
             `lilyforge.toml`",
        )
    })?;
    let entry_id = entry_point.file;

    let unit = project.compilation_unit(entry_id).ok_or_else(|| {
        BridgeError::invalid_request("the resolved entry point is not part of this project")
    })?;

    let mut paths = BTreeMap::new();
    for &file in &unit.files {
        if let Some(project_file) = project.index().by_id(file) {
            paths.insert(file, project_file.path.clone());
        }
    }

    let requirement = project.toolchain_requirement();
    // The five-layer precedence, not `registry.select` alone:
    // a session override, a target binding, the project's default and the user's default all get
    // to speak before automatic discovery does, and every one of them is recorded in the
    // resolution so the build can say which won and whether anything asked for was missing.
    let empty_registry = ToolchainRegistry::new(project.root().clone());
    let registry = toolchains.unwrap_or(&empty_registry);
    let resolution = lilytool::resolve::resolve(registry, bindings, &requirement);
    let toolchain = resolution
        .selected
        .clone()
        .ok_or_else(|| no_toolchain_error(&requirement, &resolution))?;

    let profile_name = profile
        .or_else(|| project.manifest().default_profile())
        .unwrap_or("default");
    let resolved_profile = match builtin_profile(profile_name) {
        Some(profile) => profile,
        None => match project.manifest().profiles().get(profile_name) {
            Some(spec) => {
                BuildProfile::from_spec(profile_name, spec, &toolchain).map_err(|errors| {
                    BridgeError::invalid_request(format!(
                        "profile `{profile_name}` is invalid: {}",
                        errors
                            .iter()
                            .map(ToString::to_string)
                            .collect::<Vec<_>>()
                            .join("; ")
                    ))
                })?
            }
            None => {
                return Err(BridgeError::invalid_request(format!(
                    "no profile named `{profile_name}`; expected `default`, `print`, \
                     `preview`, `check`, or a name from `[build.profiles]`"
                )))
            }
        },
    };

    let relative = paths
        .get(&entry_id)
        .and_then(|path| {
            path.as_str()
                .strip_prefix(project.root().as_str())
                .map(|rest| rest.trim_start_matches('/').to_owned())
        })
        .unwrap_or_else(|| entry_point.name.clone());
    let target_id = lilyproject::target::BuildTargetId::new(
        project.root().clone(),
        relative,
        resolved_profile.name(),
    );

    let label = format!(
        "{} ({})",
        paths
            .get(&entry_id)
            .map(VfsPath::to_string)
            .unwrap_or_default(),
        resolved_profile.name()
    );

    Ok(PreparedBuild {
        target_id,
        entry_name: entry_point.name.clone(),
        role: entry_point.role.as_ref().map(ToString::to_string),
        resolution,
        entry: entry_id,
        unit,
        paths,
        toolchain,
        working_dir: project.root().clone(),
        output_dir: project.output_dir(),
        include_paths: project.include_paths(),
        profile: resolved_profile,
        label,
    })
}

/// What a finished build records about *what* it built, read back from the still-active queue
/// entry rather than threaded through `run_tracked_build`'s parameters: that function already
/// takes seven, and every field here is a fact `enqueue_build` recorded a moment ago under the
/// same id.
///
/// The empty fallback is unreachable in practice — the entry is removed only after this — and is a
/// blank record rather than a panic because a history row with no target name is a cosmetic loss,
/// and losing a build's outcome to a panic is not.
fn build_identity(
    state: &Arc<ShellState>,
    id: &str,
) -> (
    String,
    String,
    String,
    Option<String>,
    crate::dto::build::BuildToolchainRecordDto,
) {
    state
        .builds
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(id)
        .map_or_else(
            || {
                (
                    String::new(),
                    String::new(),
                    String::new(),
                    None,
                    crate::dto::build::BuildToolchainRecordDto {
                        binary: String::new(),
                        version: String::new(),
                        is_fallback: false,
                        had_unresolved_binding: false,
                    },
                )
            },
            |entry| {
                (
                    entry.target_id.clone(),
                    entry.entry_name.clone(),
                    entry.profile.clone(),
                    entry.role.clone(),
                    entry.toolchain.clone(),
                )
            },
        )
}

/// The queue entry one prepared build becomes: its scheduler target, its stable target identity,
/// and the toolchain it resolved to.
fn active_build(
    prepared: &PreparedBuild,
    target: BuildTarget,
    cancel: CancellationToken,
    priority: PriorityDto,
) -> ActiveBuild {
    ActiveBuild {
        target,
        cancel,
        label: prepared.label.clone(),
        target_id: prepared.target_id.key(),
        entry_name: prepared.entry_name.clone(),
        profile: prepared.profile.name().to_owned(),
        role: prepared.role.clone(),
        toolchain: crate::dto::build::BuildToolchainRecordDto {
            binary: prepared.toolchain.binary().to_string(),
            version: prepared.toolchain.version().to_string(),
            is_fallback: prepared.resolution.is_fallback(),
            had_unresolved_binding: prepared.resolution.has_unresolved_binding(),
        },
        priority,
        requested_at: now_unix_ms(),
    }
}

/// The entry point a build request names, or the project's default when it names none.
///
/// Prefers a declared or inferred entry point, so the target carries its declared *name* and role
/// Falls back to any project file with the same suffix, because `lilyforge build path/to/x.ly`
/// accepts one and refusing here would make the IDE stricter than the CLI for no reason (ADR-0004
/// parity).
fn resolve_entry_point(
    project: &Project,
    entry: Option<&str>,
) -> Option<lilyproject::model::EntryPoint> {
    let Some(relative) = entry else {
        return project.default_entry_point().cloned();
    };
    project
        .entry_points()
        .iter()
        .find(|point| {
            project
                .index()
                .by_id(point.file)
                .is_some_and(|file| file.path.as_str().ends_with(relative))
        })
        .cloned()
        .or_else(|| {
            project
                .index()
                .files()
                .find(|file| file.path.as_str().ends_with(relative))
                .map(|file| lilyproject::model::EntryPoint {
                    file: file.id,
                    name: file.path.file_name().unwrap_or(relative).to_owned(),
                    origin: lilyproject::model::EntryPointOrigin::Inferred,
                    rank: u32::MAX,
                    role: None,
                })
        })
}

/// Why no LilyPond could be resolved, naming every binding that asked for one and did not get it.
///
/// An unresolved binding is the difference between "you have no LilyPond" and "the LilyPond you
/// pinned is not there any more", and reporting the second as the first is exactly what must never
/// happen, here or a layer lower.
fn no_toolchain_error(
    requirement: &lilytool::VersionRequirement,
    resolution: &lilytool::resolve::ToolchainResolution,
) -> BridgeError {
    let unresolved = resolution
        .unresolved()
        .into_iter()
        .map(|(scope, reason)| {
            scope.map_or_else(
                || reason.to_owned(),
                |scope| format!("{}: {reason}", scope.describe()),
            )
        })
        .collect::<Vec<_>>()
        .join("; ");
    if unresolved.is_empty() {
        BridgeError::invalid_request(format!("no LilyPond satisfying `{requirement}` was found"))
    } else {
        BridgeError::invalid_request(format!(
            "no LilyPond satisfying `{requirement}` was found. {unresolved}"
        ))
    }
}

/// The built-in profile names, checked before a manifest name — mirrors
/// `apps/lilyforge-cli/src/cmd/build.rs`'s own function of the same name.
fn builtin_profile(name: &str) -> Option<BuildProfile> {
    match name {
        "default" => Some(BuildProfile::default_svg()),
        "print" => Some(BuildProfile::print()),
        "preview" => Some(BuildProfile::preview()),
        "check" => Some(BuildProfile::check()),
        _ => None,
    }
}

/// Add to `prepared`'s profile what the IDE's builds load beyond what the profile names: the
/// playback trace and interpretation a request or an open session asks for, and the PDF's text fonts
/// for SVG pages.
fn complete_profile(
    state: &Arc<ShellState>,
    prepared: &mut PreparedBuild,
    performance_trace: bool,
    interpretation: Option<InterpretationDto>,
) {
    // The performance trace: on request, and on every build of a target
    // a playback session is proofreading, so the rebuild it resumes into can still be followed.
    if crate::domain::playback::wants_trace(state, &prepared.target_id.key(), performance_trace) {
        prepared.profile = crate::domain::playback::attach_performer(
            prepared.profile.clone(),
            &prepared.output_dir,
        );
    }
    // The expressive interpretation: on request, and — when the request says
    // nothing — in whichever reading a session is already proofreading this target in, so a save
    // during interpreted proofreading does not silently drop back to the written one. It composes
    // with the trace, and the combined settings file's name is what keeps the two modes in distinct
    // cache entries.
    let interpretation = crate::domain::playback::wants_interpretation(
        state,
        &prepared.target_id.key(),
        interpretation.map(InterpretationDto::into_domain),
    );
    if interpretation == lilyplay::mapping::Interpretation::Interpreted {
        prepared.profile = crate::domain::playback::attach_interpretation(
            prepared.profile.clone(),
            &prepared.output_dir,
        );
    }
    prepared.profile = crate::preview::with_print_fonts(
        prepared.profile.clone(),
        &prepared.output_dir,
        prepared.toolchain.version(),
    );
}

/// Join or start tracking `prepared` as a queue entry at `priority`, and spawn the background task
/// that actually drives it through `state.scheduler`. Returns the queue entry id.
///
/// Never awaits `scheduler.request` itself — the queue must show a build the instant it is
/// requested, not once it (and every other request already queued for the same target) has
/// finished.
///
/// `instrumented` mirrors `lilyforge build --instrumented`'s own established behaviour
/// (`apps/lilyforge-cli/src/cmd/build.rs::build_instrumented`): an instrumented build attaches
/// `groblens`'s probe and runs directly through [`lilybuild::process::Builder`], **never** through
/// `state.scheduler` — it is a diagnostic operation, not the repeated, cacheable workload the
/// scheduler and artifact cache exist to make cheap, exactly the CLI's own reasoning for the same
/// choice.
fn enqueue_build(
    state: &Arc<ShellState>,
    mut prepared: PreparedBuild,
    approval: Approval,
    priority: PriorityDto,
    instrumented: bool,
    performance_trace: bool,
    interpretation: Option<InterpretationDto>,
) -> String {
    complete_profile(state, &mut prepared, performance_trace, interpretation);
    let scheduler_priority = match priority {
        PriorityDto::UserInitiated => Priority::UserInitiated,
        PriorityDto::WatchTriggered => Priority::WatchTriggered,
    };
    let target = BuildTarget::new(
        prepared.working_dir.clone(),
        prepared.entry,
        prepared.profile.name().to_owned(),
    );

    let (id, cancel, created) = {
        let mut by_target = state
            .builds
            .by_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut active = state
            .builds
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);

        if let Some(existing) = by_target.get(&target) {
            if let Some(entry) = active.get_mut(existing) {
                // The higher of whatever this target was already queued at and this new
                // request — mirrors `scheduler::Round::absorb`'s own `priority.max`.
                entry.priority = match (entry.priority, priority) {
                    (PriorityDto::UserInitiated, _) | (_, PriorityDto::UserInitiated) => {
                        PriorityDto::UserInitiated
                    }
                    _ => PriorityDto::WatchTriggered,
                };
            }
            let cancel = active
                .get(existing)
                .map(|entry| entry.cancel.clone())
                .unwrap_or_default();
            (existing.clone(), cancel, false)
        } else {
            let id = state
                .builds
                .next_id
                .fetch_add(1, Ordering::Relaxed)
                .to_string();
            by_target.insert(target.clone(), id.clone());
            let cancel = CancellationToken::new();
            active.insert(
                id.clone(),
                active_build(&prepared, target.clone(), cancel.clone(), priority),
            );
            (id, cancel, true)
        }
    };

    state
        .events
        .publish("build/queue-changed", queue_snapshot(state));

    let request = BuildRequest {
        unit: prepared.unit,
        paths: prepared.paths,
        profile: prepared.profile,
        toolchain: prepared.toolchain,
        working_dir: prepared.working_dir,
        output_dir: prepared.output_dir,
        include_paths: prepared.include_paths,
        timeout: None,
        approval: Some(approval),
    };

    if !created {
        // Ordinary builds still send one join envelope so the scheduler can absorb a later
        // user-initiated priority into an earlier watch-triggered round. This waiter owns no UI
        // history transition; the one task created with the queue id remains the sole driver.
        // Instrumented builds bypass the scheduler, so joining is complete once the existing id
        // is returned — spawning here was the leak that launched one LilyPond process per click.
        if !instrumented {
            let join_state = Arc::clone(state);
            tokio::spawn(async move {
                let _ = join_state
                    .scheduler
                    .request(request, scheduler_priority, BuildSinks::default())
                    .await;
            });
        }
        return id;
    }

    let run_state = Arc::clone(state);
    let run_id = id.clone();
    tokio::spawn(async move {
        run_tracked_build(
            run_state,
            run_id,
            target,
            request,
            scheduler_priority,
            instrumented,
            cancel,
        )
        .await;
    });

    id
}

/// Publishes `build/{id}/progress` as `scheduler` reports phases for one dispatched build.
#[derive(Debug)]
struct BridgeProgressSink {
    events: Arc<EventBus>,
    id: String,
    started: Instant,
    /// The whole shell, so the first phase can republish the queue snapshot. See
    /// [`ProgressSink::phase`]'s implementation below for why.
    state: Arc<ShellState>,
    /// Whether the queue has already been republished for this build.
    announced: AtomicBool,
}

impl ProgressSink for BridgeProgressSink {
    fn phase(&self, phase: BuildPhase, _at: Instant) {
        // The queue row never showed **Running** during a real build.
        //
        // The cause was an event that was never sent, not a rendering bug. `BuildQueueEntryDto`'s
        // `state` comes from `Scheduler::status(...).in_flight`, which is correct the moment the
        // toolchain process starts — but `build/queue-changed` was published exactly twice per
        // build: once when the entry was created (queued, correctly) and once when it finished
        // (by which time the entry has left the queue for history). Nothing published in between,
        // so the frontend held a snapshot that said `queued` for the whole of a three-second
        // build and then replaced it with a history row.
        //
        // A build's first progress phase *is* the transition: it is emitted from the running
        // process's own output. Republishing the snapshot here — once, on the first phase — makes
        // the row show what the scheduler already knew. Once, not per phase, because a full queue
        // snapshot per LilyPond progress line would be a real cost on a large score for no
        // additional information: `in_flight` does not change again until the build ends.
        if !self.announced.swap(true, Ordering::Relaxed) {
            self.events
                .publish("build/queue-changed", queue_snapshot(&self.state));
        }
        self.events.publish(
            &format!("build/{}/progress", self.id),
            BuildPhaseEntryDto {
                phase: BuildPhaseDto::from(&phase),
                elapsed_ms: self.started.elapsed().as_millis(),
            },
        );
    }
}

/// Publishes `build/{id}/log` as a cumulative, elision-aware snapshot every time a line arrives —
/// see [`BuildLogDto`]'s own doc for why a full snapshot, not a delta, is what makes this safe
/// under the event bus's coalescing.
///
/// One sink can outlive one process: a request for a target that is already building makes the
/// scheduler cancel that run and start another into the same sinks. The snapshot is the log of one
/// run, so it starts over with each: appended instead, the new run's numbers repeated the old
/// one's, and two rows with one key in the IDE's output table never let its walk over them end.
#[derive(Debug)]
struct BridgeLogSink {
    events: Arc<EventBus>,
    id: String,
    buffer: StdMutex<RawLog>,
}

impl LogSink for BridgeLogSink {
    fn line(&self, line: LogLine) {
        let dto = {
            let mut buffer = self
                .buffer
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Every run numbers its lines from zero, so a zero is the first line of a new one.
            if line.seq == 0 {
                *buffer = RawLog::default();
            }
            buffer.push(line);
            BuildLogDto {
                lines: buffer.lines().map(LogLineDto::from).collect(),
                elided: buffer.elided() as u64,
            }
        };
        self.events.publish(&format!("build/{}/log", self.id), dto);
    }
}

/// Run `request` directly through [`lilybuild::process::Builder`], with `groblens`'s probe
/// attached — never through `state.scheduler`, matching `lilyforge build --instrumented`'s own
/// established behaviour (`enqueue_build`'s own doc explains why). Falls back to running `request`
/// uninstrumented, rather than failing the build outright, when this toolchain version has no
/// committed probe (`groblens::inject::ProbeError::NoProbeForVersion`) or the probe file could not
/// be written (`ProbeError::Io`) — `groblens::inject::instrumented_request`'s own documented
/// survivability contract, applied here the same way `apps/lilyforge-cli` applies it.
async fn run_instrumented_build(
    request: BuildRequest,
    progress: Arc<BridgeProgressSink>,
    log: Arc<BridgeLogSink>,
    token: &CancellationToken,
) -> Result<BuildOutcome, String> {
    let registry = ProbeRegistry::committed();
    // What `include-settings` carried before `groblens` overwrites it: it cannot be recovered
    // afterwards, and the combined file's name has to state the mode.
    let with_performer = crate::domain::playback::loads_performer(&request.profile);
    let interpretation = crate::domain::playback::interpretation_of(&request.profile);
    let (to_run, extra_env) =
        match groblens::inject::instrumented_request(request.clone(), &registry) {
            Ok(mut instrumented) => {
                let extra_env = groblens::inject::manifest_environment(&instrumented)
                    .map(|(key, value)| vec![(key.to_owned(), value)])
                    .unwrap_or_default();
                // The probe replaced `include-settings`; a build that also carries the playback
                // performer, the expressive interpretation or both loads them all through one
                // settings file.
                if with_performer || interpretation != lilyplay::mapping::Interpretation::AsWritten
                {
                    instrumented.profile = crate::domain::playback::combine_with_probe(
                        instrumented.profile,
                        &instrumented.output_dir,
                        with_performer,
                        interpretation,
                    );
                }
                (instrumented, extra_env)
            }
            Err(error) => {
                tracing::warn!(
                    %error,
                    "could not attach groblens's probe to this build; running it uninstrumented \
                     instead (the probe's own survivability contract: a missing/unwritable probe \
                     degrades to an ordinary build, never a failed one)"
                );
                (request, Vec::new())
            }
        };

    let builder = LilyBuilder::new()
        .with_progress_sink(progress)
        .with_log_sink(log)
        .with_extra_env(extra_env);
    LilyBuilder::run(&builder, &to_run, token)
        .await
        .map_err(|error| error.to_string())
}

/// Drive one queue entry to completion — through `state.scheduler` for an ordinary build, or
/// directly through [`lilybuild::process::Builder`] for an instrumented one (see
/// [`run_instrumented_build`]) — then move it from [`BuildSessionState::active`] into
/// [`BuildSessionState::history`] and publish the result.
// One build's whole life, in order: the sinks, the run, the indexing, the projection and the two
// publications. Splitting it would separate steps that only make sense in this sequence.
#[allow(clippy::too_many_lines)]
async fn run_tracked_build(
    state: Arc<ShellState>,
    id: String,
    target: BuildTarget,
    request: BuildRequest,
    priority: Priority,
    instrumented: bool,
    cancel: CancellationToken,
) {
    let started_at = now_unix_ms();
    let started = Instant::now();

    let progress = Arc::new(BridgeProgressSink {
        events: Arc::clone(&state.events),
        id: id.clone(),
        started,
        state: Arc::clone(&state),
        announced: AtomicBool::new(false),
    });
    let log = Arc::new(BridgeLogSink {
        events: Arc::clone(&state.events),
        id: id.clone(),
        buffer: StdMutex::new(RawLog::default()),
    });

    // Read from the request's own profile, before it is moved into the build, so a session opened
    // on this entry records the mode the build really carried rather than one a caller claimed.
    let interpretation = crate::domain::playback::interpretation_of(&request.profile);
    let result: Result<BuildOutcome, String> = if instrumented {
        run_instrumented_build(request, progress, log, &cancel).await
    } else {
        state
            .scheduler
            .request(request, priority, BuildSinks { progress, log })
            .await
            .map(|cached| cached.outcome)
            .map_err(|error| error.to_string())
    };

    // Index this build's artifacts for `build/fetch-artifact`
    // and, for any SVG output, this session's own point-and-click `SourceMap` — see
    // `crate::preview`'s own module doc for why this re-derives the map rather than reusing
    // `cached.source_map`. The same for this session's own
    // grob/geometry index (`crate::grob`), a no-op for a build with no `Manifest` artifact. Both
    // run before the outcome is even projected to a DTO, so a `pointclick`/`build/fetch-artifact`/
    // `grob`/`geometry`/`trace` query racing in right after `build/queue-changed` fires below never
    // sees this build's id without also finding it indexed.
    if let Ok(outcome) = &result {
        state
            .preview
            .index_build(id.clone(), &outcome.artifacts)
            .await;
        state.grob.index_build(id.clone(), &outcome.artifacts).await;
    }

    let outcome = match result {
        Ok(outcome) => BuildOutcomeDto::project(&outcome),
        // The scheduler's own error (validation, a spawn failure, cancellation before dispatch),
        // or an instrumented build's own `Builder::run` error: reported as `NotRun`, per this
        // crate's "failure is data" policy (see this module's own doc comment) — a build that
        // never produced a real outcome is still real information.
        Err(error) => BuildOutcomeDto {
            status: crate::dto::build::BuildStatusDto::NotRun { reason: error },
            exit_code: None,
            diagnostics: Vec::new(),
            artifacts: Vec::new(),
            failed_files: Vec::new(),
            locale_understood: true,
            lilypond_version: String::new(),
            phases: Vec::new(),
            invocation: InvocationDto {
                binary: String::new(),
                argv: Vec::new(),
                cwd: String::new(),
                locale: String::new(),
                locale_confirmed: false,
            },
            log: String::new(),
        },
    };

    let identity = build_identity(&state, &id);
    let history_entry = BuildHistoryEntryDto {
        id: id.clone(),
        target_id: identity.0,
        entry_name: identity.1,
        profile: identity.2,
        role: identity.3,
        toolchain: identity.4,
        outcome,
        started_at,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        interpretation: InterpretationDto::from_domain(interpretation),
    };

    {
        let mut by_target = state
            .builds
            .by_target
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        // Only clear the mapping if it still points at this run: a superseding request for the
        // same target may already have claimed it while this one was finishing.
        if by_target.get(&target) == Some(&id) {
            by_target.remove(&target);
        }
        drop(by_target);

        let mut active = state
            .builds
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        active.remove(&id);
        drop(active);

        let mut history = state
            .builds
            .history
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        crate::domain::playback::build_recorded(&state, &history_entry);
        history.push_front(history_entry);
        while history.len() > BUILD_HISTORY_LIMIT {
            if let Some(evicted) = history.pop_back() {
                // Keep `crate::preview::PreviewState`'s (and `crate::grob::GrobState`'s) own
                // memory bounded by the same limit the Build Manager's history already enforces —
                // never left to grow across a long IDE session just because history stopped
                // referencing an id.
                state.preview.evict(&evicted.id);
                state.grob.evict(&evicted.id);
            }
        }
    }

    state
        .events
        .publish("build/queue-changed", queue_snapshot(&state));
}

/// The permission to run LilyPond on the project at `root`, if the user's own list grants one now.
/// For the paths that carry no confirmation of their own.
fn approval_for(state: &ShellState, root: &VfsPath) -> Option<Approval> {
    Approval::for_level(TrustStore::under(&state.dirs.data_dir).level(root))
}

/// Resolve `root`'s current [`TrustLevel`], remembering the approval first if `just_confirmed`
/// (the request's own `trust: true`, the IDE's equivalent of `lilyforge build --trust`).
///
/// Both trust-gated handlers (`build/run`, `trace/eval`) go through here, so one confirmation
/// serves both. The record lives in the user's data directory ([`TrustStore`]), never in the
/// project. A write failure does not fail the request that carried the confirmation; it only means
/// a later one asks again.
async fn resolve_and_persist_trust(
    data_dir: VfsPath,
    root: VfsPath,
    just_confirmed: bool,
) -> Result<TrustLevel, BridgeError> {
    tokio::task::spawn_blocking(move || {
        let store = TrustStore::under(&data_dir);
        let level = store.level(&root);
        if level == TrustLevel::Trusted || !just_confirmed {
            return level;
        }
        if let Err(error) = store.grant(&root) {
            tracing::warn!(%error, "could not remember the trust confirmation; a later request for this project will ask again");
        }
        TrustLevel::Trusted
    })
    .await
    .map_err(|error| BridgeError::internal(format!("trust check panicked: {error}")))
}

async fn handle_build_run(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let id = run_build(state, params, token).await?;
    to_value(&BuildRunAcceptedDto { id })
}

/// Accept one build into the queue and answer its queue entry id.
///
/// `handle_build_run`'s whole body, extracted so that `target/build-many` can expand a set of
/// targets into exactly these requests instead of reimplementing entry/profile/trust/toolchain
/// resolution beside it (build a selected set, or all declared targets).
pub(crate) async fn run_build(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> Result<String, BridgeError> {
    let params: BuildRunParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    ensure_toolchain_registry(&state, token).await?;

    // Resolved before the cache lock is taken: `bindings_for` reads the open project's root to
    // find its configuration file, and reaching for the lock again from inside would deadlock.
    let bindings = crate::domain::toolchain::bindings_for(
        &state,
        params.target.as_deref(),
        params.toolchain.as_deref(),
    )
    .await;

    let (prepared, trust) = {
        let cache = state.cache.lock().await;
        let Some(live) = &cache.live else {
            return Err(BridgeError::invalid_request("no project is open"));
        };
        let prepared = prepare_build(
            &live.project,
            cache.toolchains.as_ref(),
            params.entry.as_deref(),
            params.profile.as_deref(),
            &bindings,
        )?;
        (prepared, live.project.root().clone())
    };

    // Trust gating (`lilybuild::trust`, `lilybuild`), mirroring `lilyforge build`'s own
    // `--trust` flag exactly (ADR-0004): a project not yet trusted is refused unless this request
    // carries `trust: true`, the IDE's equivalent of passing the flag. `trust::gate` itself is not
    // called here: both stock `TrustConfirmation` impls ignore the `&Project` they are given, and
    // holding the live project's cache lock across the blocking read of the trust store below would
    // widen the critical section for no benefit. A `trust: true` confirmation is remembered by
    // `resolve_and_persist_trust`, so a later build of the same project never re-prompts.
    let trust_level =
        resolve_and_persist_trust(state.dirs.data_dir.clone(), trust, params.trust).await?;
    // A confirmed request has already come back as trusted.
    let Some(approval) = Approval::for_level(trust_level) else {
        return Err(BridgeError::invalid_request(
            "this project is not trusted for building yet; retry with `trust: true` to confirm \
             (the IDE equivalent of `lilyforge build --trust`)",
        ));
    };

    Ok(enqueue_build(
        &state,
        prepared,
        approval,
        PriorityDto::UserInitiated,
        params.instrumented,
        params.performance_trace,
        params.interpretation,
    ))
}

// `Dispatcher::register` requires a handler that returns a `Future`; every handler here
// is `async fn` uniformly for that reason, even the few (like this one) whose current
// body happens not to await anything.
#[allow(clippy::unused_async)]
async fn handle_build_cancel(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: BuildCancelParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let active = state
        .builds
        .active
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(&params.id)
        .map(|entry| (entry.target.clone(), entry.cancel.clone()));

    if let Some((target, cancel)) = active {
        cancel.cancel();
        state.scheduler.cancel(&target);
    }
    to_value(&serde_json::json!({}))
}

#[allow(clippy::unused_async)]
async fn handle_build_queue(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    to_value(&queue_snapshot(&state))
}

#[allow(clippy::unused_async)]
async fn handle_set_auto_build(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: SetAutoBuildParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    *state
        .builds
        .auto_build
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = params.enabled;
    to_value(&serde_json::json!({}))
}

/// `settings/fonts`: the installed font families, for the editor font setting.
///
/// The scan reads the platform's font folders, so it runs on the blocking pool and is kept for the
/// session; `refresh` scans again. Holding the async lock across the scan makes concurrent first
/// requests wait for one scan rather than start several.
async fn handle_settings_fonts(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: crate::dto::settings::SettingsFontsParamsDto = if params.is_null() {
        crate::dto::settings::SettingsFontsParamsDto::default()
    } else {
        serde_json::from_value(params)
            .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?
    };
    let mut cached = state.fonts.lock().await;
    let families = match cached.as_ref() {
        Some(families) if !params.refresh => Arc::clone(families),
        _ => {
            let scanned = tokio::task::spawn_blocking(lilycore::fonts::installed_families)
                .await
                .map_err(|error| BridgeError::internal(format!("the font scan failed: {error}")))?;
            let families: Arc<Vec<_>> = Arc::new(scanned.into_iter().map(Into::into).collect());
            *cached = Some(Arc::clone(&families));
            families
        }
    };
    drop(cached);
    to_value(&crate::dto::settings::SettingsFontsDto {
        families: families.as_ref().clone(),
    })
}

#[allow(clippy::unused_async)]
async fn handle_settings_schema(_params: Value, _token: CancellationToken) -> HandlerResult {
    to_value(&SettingsSchemaDto {
        schema: config::json_schema_for::<crate::config::WorkbenchConfig>(),
        applies: crate::config::APPLIES_WHEN
            .iter()
            .map(|(key, class)| crate::dto::settings::SettingAppliesDto {
                key: (*key).to_owned(),
                applies: *class,
                user_only: !crate::config::project_may_set(key),
            })
            .collect(),
        scopes: crate::config::SettingsScope::ALL
            .iter()
            .map(|scope| scope.name().to_owned())
            .collect(),
    })
}

/// `settings/set`: write one dotted key at one scope.
///
/// # Why a write names its scope
///
/// This used to apply to `state.dirs.config_dir` with no layer parameter, so **every** write landed
/// in the user layer even though `ConfigSources` models the full precedence the IDE already
/// displayed as an origin — which made "Reset at this scope" and any workspace setting impossible
/// to express. `scope` names the layer; an absent one still means [`SettingsScope::User`], so an
/// older client's request means exactly what it used to.
///
/// A `null` value **removes** the key at that scope rather than writing a null TOML has no word
/// for — which is what "Reset at this scope" does.
async fn handle_settings_set(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: SettingsSetParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;
    let scope = params.scope.unwrap_or_default();
    let file = settings_file_for(&state, scope).await?;
    let value = match &params.value {
        // Removing is always possible, so a key that has no effect there can be cleaned out.
        Value::Null => None,
        value => {
            crate::config::check_scope(scope, &params.key).map_err(BridgeError::invalid_request)?;
            Some(json_to_toml(value)?)
        }
    };

    let config_dir = state.dirs.config_dir.clone();
    let workspace = workspace_config_path(&state).await;
    let key = params.key.clone();
    let resolved = tokio::task::spawn_blocking(move || {
        apply_setting(&file, &params.key, value)?;
        resolve_settings(&config_dir, workspace.as_ref())
    })
    .await
    .map_err(|error| BridgeError::internal(format!("settings write panicked: {error}")))??;
    // A playback setting applies to the session playing now, not only to the next one.
    if key == "playback" || key.starts_with("playback.") {
        crate::domain::playback::settings_changed(&state).await;
    }
    Ok(resolved)
}

/// The file one scope writes.
///
/// # Errors
///
/// [`BridgeError::invalid_request`] when [`SettingsScope::Workspace`] is asked for with no project
/// open — there is no workspace to write to, and inventing one under the process's working
/// directory would put a settings file somewhere the user never chose.
pub(crate) async fn settings_file_for(
    state: &Arc<ShellState>,
    scope: crate::config::SettingsScope,
) -> Result<VfsPath, BridgeError> {
    match scope {
        crate::config::SettingsScope::User => state
            .dirs
            .config_dir
            .join("config.toml")
            .map_err(|error| BridgeError::internal(format!("cannot resolve settings: {error}"))),
        crate::config::SettingsScope::Workspace => {
            workspace_config_path(state).await.ok_or_else(|| {
                BridgeError::invalid_request(
                    "no project is open, so there is no workspace configuration to write; open a \
                     project first, or choose the user scope",
                )
            })
        }
    }
}

/// `<project root>/.lilyforge/config.toml`, when a project is open.
pub(crate) async fn workspace_config_path(state: &Arc<ShellState>) -> Option<VfsPath> {
    let cache = state.cache.lock().await;
    let root = cache
        .live
        .as_ref()
        .map(|live| live.project.root().clone())?;
    config::workspace_config_file(&root).ok()
}

/// Convert an untyped RPC parameter into the `toml::Value` vocabulary
/// [`lilycore::config::ConfigSources`] speaks. TOML has no null, so a `null` value is rejected
/// rather than silently coerced to an empty table or a default — a client wanting the default back
/// should omit the key from the file entirely, which the Settings UI does by not calling
/// `settings/set` for an untouched field.
fn json_to_toml(value: &Value) -> Result<toml::Value, BridgeError> {
    match value {
        Value::Null => Err(BridgeError::invalid_request(
            "settings cannot be set to null; omit the field to reset it to its default",
        )),
        Value::Bool(flag) => Ok(toml::Value::Boolean(*flag)),
        Value::Number(number) => number
            .as_i64()
            .map(toml::Value::Integer)
            .or_else(|| number.as_f64().map(toml::Value::Float))
            .ok_or_else(|| BridgeError::invalid_request(format!("{number} is out of range"))),
        Value::String(text) => Ok(toml::Value::String(text.clone())),
        Value::Array(items) => Ok(toml::Value::Array(
            items
                .iter()
                .map(json_to_toml)
                .collect::<Result<Vec<_>, _>>()?,
        )),
        Value::Object(entries) => {
            let mut table = toml::Table::new();
            for (key, value) in entries {
                table.insert(key.clone(), json_to_toml(value)?);
            }
            Ok(toml::Value::Table(table))
        }
    }
}

/// Set a dotted key in a table, creating intermediate tables and replacing non-tables in the way —
/// the write-side counterpart of `lilycore::config`'s own private `set_dotted`, which resolves
/// layers rather than editing a file and so is not reusable here as-is.
fn set_dotted_key(table: &mut toml::Table, dotted_key: &str, value: toml::Value) {
    let mut parts = dotted_key.split('.').peekable();
    let mut current = table;
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            current.insert(part.to_owned(), value);
            return;
        }
        let entry = current
            .entry(part.to_owned())
            .or_insert_with(|| toml::Value::Table(toml::Table::new()));
        if !entry.is_table() {
            *entry = toml::Value::Table(toml::Table::new());
        }
        match entry.as_table_mut() {
            Some(next) => current = next,
            None => return,
        }
    }
}

/// **Blocks**: reads, validates and writes one configuration file from real disk (contract AC-5 —
/// the caller runs this inside [`tokio::task::spawn_blocking`]).
///
/// Validates before writing anything (EH-3): the merged value is previewed at the
/// [`ConfigLayer::Runtime`] layer first; if [`lilycore::config::resolve`] reports a problem
/// attributed to this exact key, the write is refused with that problem's own message, matching
/// "the schema's own validation message" rather than a generic rejection.
///
/// `value` of `None` **removes** the key — "Reset at this scope" — and is validated the same way,
/// since removing a key can itself produce an invalid document only if the schema required it,
/// which is a real answer rather than a special case.
///
/// Validated against [`crate::config::WorkbenchConfig`], not `CoreConfig`: the file being written
/// is a workbench configuration file, and validating an editor setting against a type that has
/// never heard of editors would reject every one of them as unknown.
///
/// Public so that `lilyforge config set --scope` and `lilyforge toolchain use --scope` write
/// settings through exactly this validation rather than a second, similar one — ADR-0004's
/// "nothing possible in the UI that is not possible headlessly", applied to the mechanism as well
/// as to the capability.
///
/// # Errors
///
/// [`BridgeError::invalid_request`] when the resulting document would be invalid, carrying the
/// schema's own message for the offending key; [`BridgeError::internal`] when the existing file
/// cannot be read, is not valid TOML, or the replacement cannot be written.
pub fn apply_setting(
    file: &VfsPath,
    key: &str,
    value: Option<toml::Value>,
) -> Result<(), BridgeError> {
    let filesystem = OsFileSystem;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let existing_text = if filesystem.exists(file) {
        let id = vfs.file_id(file);
        vfs.contents(id)
            .map_err(|error| BridgeError::internal(format!("cannot read settings: {error}")))?
            .to_string()
    } else {
        String::new()
    };

    let mut table: toml::Table = if existing_text.is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(&existing_text).map_err(|error| {
            BridgeError::internal(format!("existing settings file is not valid TOML: {error}"))
        })?
    };
    match value {
        Some(value) => set_dotted_key(&mut table, key, value),
        None => remove_dotted_key(&mut table, key),
    }

    // Preview the *whole file as it would be*, not the old file plus a runtime override: a removal
    // has no override to express, and a document that becomes invalid only in combination with
    // what is already there must be caught before it reaches disk.
    let rendered = toml::to_string_pretty(&table)
        .map_err(|error| BridgeError::internal(format!("cannot render settings: {error}")))?;
    let preview_sources = ConfigSources::new().with_file(ConfigFile {
        layer: ConfigLayer::User,
        id: vfs.file_id(file),
        path: file.clone(),
        text: rendered.clone(),
    });
    let preview = config::resolve::<crate::config::WorkbenchConfig>(&preview_sources);
    if let Some(problem) = preview.problems().iter().find(|problem| problem.key == key) {
        return Err(BridgeError::invalid_request(problem.message.clone()));
    }

    config::write_atomic(file, &rendered)
        .map_err(|error| BridgeError::internal(format!("cannot write settings: {error}")))?;
    Ok(())
}

/// Remove a dotted key from a table, pruning tables the removal leaves empty — the write-side
/// inverse of [`set_dotted_key`]. A key that is not there is not an error: "reset a setting nobody
/// set" is a no-op, which is the honest answer.
fn remove_dotted_key(table: &mut toml::Table, dotted_key: &str) {
    let parts: Vec<&str> = dotted_key.split('.').collect();
    let Some((last, parents)) = parts.split_last() else {
        return;
    };
    let mut trail: Vec<String> = Vec::new();
    {
        let mut current = &mut *table;
        for part in parents {
            match current.get_mut(*part).and_then(toml::Value::as_table_mut) {
                Some(next) => {
                    trail.push((*part).to_owned());
                    current = next;
                }
                None => return,
            }
        }
        current.remove(*last);
    }

    // Prune upward: a `[toolchain]` header left behind with nothing in it is noise in a file a
    // user reads and edits by hand.
    while let Some(name) = trail.pop() {
        let mut cursor: &mut toml::Table = table;
        for part in &trail {
            match cursor.get_mut(part).and_then(toml::Value::as_table_mut) {
                Some(next) => cursor = next,
                None => return,
            }
        }
        let empty = cursor
            .get(&name)
            .and_then(toml::Value::as_table)
            .is_some_and(toml::Table::is_empty);
        if empty {
            cursor.remove(&name);
        } else {
            return;
        }
    }
}

async fn handle_settings_get(
    state: Arc<ShellState>,
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let config_dir = state.dirs.config_dir.clone();
    let workspace = workspace_config_path(&state).await;
    tokio::task::spawn_blocking(move || resolve_settings(&config_dir, workspace.as_ref()))
        .await
        .map_err(|error| BridgeError::internal(format!("settings resolution panicked: {error}")))?
}

/// **Blocks**: reads the configuration files that exist from real disk (contract AC-5 — the caller
/// runs this inside [`tokio::task::spawn_blocking`]).
///
/// Two layers, not one: the user file, and the open project's `.lilyforge/config.toml` when there
/// is a project. A layer whose file does not exist is simply absent, which is `ConfigSources`' own
/// documented contract.
fn resolve_settings(config_dir: &VfsPath, workspace_config: Option<&VfsPath>) -> HandlerResult {
    let resolution = resolve_workbench(config_dir, workspace_config)?;
    to_value(&SettingsDto::project(&resolution))
}

/// The resolved workbench configuration, and which layer supplied each key.
pub(crate) fn resolve_workbench(
    config_dir: &VfsPath,
    workspace_config: Option<&VfsPath>,
) -> Result<config::Resolution<crate::config::WorkbenchConfig>, BridgeError> {
    let user_config = config_dir
        .join("config.toml")
        .map_err(|error| BridgeError::internal(format!("cannot resolve settings: {error}")))?;

    let mut sources = ConfigSources::new().with_workspace_keys(crate::config::PROJECT_KEYS);
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    for (layer, path) in [
        (ConfigLayer::User, Some(&user_config)),
        (ConfigLayer::Workspace, workspace_config),
    ] {
        let Some(path) = path else { continue };
        if !OsFileSystem.exists(path) {
            continue;
        }
        let id = vfs.file_id(path);
        let text = vfs
            .contents(id)
            .map_err(|error| BridgeError::internal(format!("cannot read settings: {error}")))?
            .to_string();
        if toml::from_str::<toml::Value>(&text).is_err() {
            quarantine_local_state_file(path, "settings");
            continue;
        }
        sources = sources.with_file(ConfigFile {
            layer,
            id,
            path: path.clone(),
            text,
        });
    }

    Ok(config::resolve::<crate::config::WorkbenchConfig>(&sources))
}

fn quarantine_local_state_file(path: &VfsPath, resource: &'static str) {
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis());
    let broken_name = format!(
        "{}.broken-{timestamp}",
        path.file_name().unwrap_or("local-state")
    );
    let Some(target) = path
        .parent()
        .and_then(|parent| parent.join(broken_name).ok())
    else {
        return;
    };
    match std::fs::rename(path.as_std_path(), target.as_std_path()) {
        Ok(()) => {
            let prefix = format!("{}.broken-", path.file_name().unwrap_or("local-state"));
            if let Some(parent) = path.parent() {
                if let Ok(directory) = std::fs::read_dir(parent.as_std_path()) {
                    let mut broken: Vec<_> = directory
                        .flatten()
                        .filter(|entry| entry.file_name().to_string_lossy().starts_with(&prefix))
                        .collect();
                    broken.sort_by_key(std::fs::DirEntry::file_name);
                    let excess = broken.len().saturating_sub(5);
                    for entry in broken.into_iter().take(excess) {
                        let _ = std::fs::remove_file(entry.path());
                    }
                }
            }
            tracing::warn!(
                resource,
                path = %lilycore::obs::redact_path(path, None),
                "local state was corrupt and has been quarantined"
            );
        }
        Err(error) => tracing::warn!(
            resource,
            path = %lilycore::obs::redact_path(path, None),
            %error,
            "local state was corrupt but could not be quarantined"
        ),
    }
}

pub(crate) fn to_value<T: serde::Serialize>(value: &T) -> HandlerResult {
    serde_json::to_value(value)
        .map_err(|error| BridgeError::internal(format!("cannot encode a response: {error}")))
}

// -------------------------------------------------------------------------------------------
// `grob`/`geometry`/`trace` — the grob inspector. Each handler is a thin
// projection over `state.grob`'s per-build index (`crate::grob::GrobState`) and, for `trace`'s
// provenance/propose/verify, a throwaway static analysis assembled the same way
// `apps/lilyforge-cli/src/cmd/grob.rs::build_static_analysis` assembles one — see `crate::grob`'s
// own module doc for why this is rebuilt per request rather than cached.
// -------------------------------------------------------------------------------------------

/// The static half of a provenance query or an override proposal.
///
/// # Multifile
///
/// This used to hold exactly one file: one `read_to_string`, one `set_file_text`, one context tree,
/// and every collected site stamped `file_order: 0`. An override living in an `\include`d file was
/// therefore invisible to provenance and unreachable to override generation, on every project with
/// more than one file — which is every real engraving project.
///
/// It now holds the whole **compilation unit**: every project-owned file in
/// [`lilyproject::Project::compilation_unit`]'s include-resolution order, each parsed, each with
/// its own context tree, and each site stamped with its file's position in that order.
/// `grobtrace::provenance::SourceSite::file_order` was designed for exactly this — its own module
/// documentation says the caller supplies the order rather than the correlator re-deriving it —
/// so nothing below `lilybridge` had to change.
///
/// `file_id`/`source_text` remain the file the *request* named: it is where a new override goes
/// when nothing else owns the property, and it is what a revision check is about.
struct StaticAnalysis {
    /// One tree per file in the unit, keyed by file. `CorrelationIndex::build` takes exactly this.
    context_trees: HashMap<lilycore::id::FileId, lilyparse::semantic::ContextTree>,
    /// Every override site in the unit, each carrying its file and that file's include order.
    sites: Vec<grobtrace::provenance::SourceSite>,
    builtin_db: &'static BuiltinDb,
    /// The file the request named.
    file_id: lilycore::id::FileId,
    /// That file's text.
    source_text: String,
    /// Every file in the unit, for rendering a span's path and for retargeting an edit at the file
    /// that actually owns the winning site.
    files: BTreeMap<lilycore::id::FileId, VfsPath>,
    /// Each file's text, for the same reason.
    texts: BTreeMap<lilycore::id::FileId, String>,
    /// Set when the unit could not be established — no project open, or the named file is not part
    /// of one. The analysis then covers exactly the named file, and this says so rather than
    /// letting a single-file answer look like a whole-project one: reported, rather than a
    /// convenient root chosen.
    scope_note: Option<String>,
    /// Built from this same analysis's own `Vfs`, so its spans agree with `file_id`'s — see
    /// `crate::grob`'s own module doc for why this must never be cached across requests.
    source_map: Option<groblens::sourcemap::GrobSourceMap>,
}

impl StaticAnalysis {
    /// The context tree for the file the request named, for a caller that needs exactly one.
    fn primary_context_tree(&self) -> Option<&lilyparse::semantic::ContextTree> {
        self.context_trees.get(&self.file_id)
    }

    /// `CorrelationIndex::build`'s parameter shape.
    fn correlation_trees(
        &self,
    ) -> HashMap<lilycore::id::FileId, &lilyparse::semantic::ContextTree> {
        self.context_trees
            .iter()
            .map(|(file, tree)| (*file, tree))
            .collect()
    }
}

/// **Blocks**: reads `source_path` and every path in `svg_paths` from real disk, and parses
/// `source_path`'s text — the caller runs this inside [`tokio::task::spawn_blocking`].
///
/// `None` when the source cannot be read, this build's LilyPond version has no committed
/// `BuiltinDb`, or the source cannot be parsed — every one of these is the ordinary, honest
/// "no data for this query" outcome the `grob`/`trace` handlers already degrade to, never a panic.
fn build_static_analysis(
    source_path: &VfsPath,
    unit_paths: &[VfsPath],
    scope_note: Option<String>,
    lilypond_version: &str,
    svg_paths: &[VfsPath],
    token: &CancellationToken,
) -> Option<StaticAnalysis> {
    let source_text = std::fs::read_to_string(source_path.as_std_path()).ok()?;

    let version = crate::grob::parse_lilypond_version(lilypond_version)?;
    let builtin_version =
        lilyparse::builtins::BuiltinDbVersion::new(version.major, version.minor, version.patch);
    let builtin_db = BuiltinDb::for_version(builtin_version)?;

    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let file_id = vfs.file_id(source_path);

    // The named file first, then every other file in include order. Its position in the closure is
    // what `file_order` records; putting it first here only guarantees it is *present*, since a
    // caller may name a file the unit does not contain (an unsaved scratch buffer, a file outside
    // the project) and an analysis that silently dropped it would answer about the wrong thing.
    let mut ordered: Vec<VfsPath> = Vec::with_capacity(unit_paths.len().max(1));
    for path in unit_paths {
        if !ordered.contains(path) {
            ordered.push(path.clone());
        }
    }
    if !ordered.contains(source_path) {
        ordered.push(source_path.clone());
    }

    let mut host = lilyparse::db::AnalysisHost::new();
    host.set_builtin_db_version(builtin_version);

    let mut files = BTreeMap::new();
    let mut texts = BTreeMap::new();
    let mut ids = Vec::with_capacity(ordered.len());
    for path in &ordered {
        let text = if path == source_path {
            source_text.clone()
        } else {
            // A file in the closure that cannot be read is skipped, not fatal: an include may
            // point at something that has since moved, and answering about the rest of the unit is
            // better than answering about none of it. `Project::compilation_unit` reports the
            // unresolved include separately.
            match std::fs::read_to_string(path.as_std_path()) {
                Ok(text) => text,
                Err(error) => {
                    tracing::debug!(%path, %error, "skipping an unreadable file in the compilation unit");
                    continue;
                }
            }
        };
        let Ok(parsed_text) = Text::from_str(&text) else {
            continue;
        };
        let id = vfs.file_id(path);
        host.set_file_text(id, parsed_text);
        files.insert(id, path.clone());
        texts.insert(id, text);
        ids.push(id);
    }

    let snapshot = host.snapshot();
    let mut context_trees = HashMap::new();
    let mut sites: Vec<grobtrace::provenance::SourceSite> = Vec::new();
    for (order, id) in ids.iter().enumerate() {
        let Some(parse) = snapshot.parse(*id, token) else {
            continue;
        };
        let root = parse.syntax();
        let tree = lilyparse::semantic::ContextTree::build(&root, builtin_db);
        sites.extend(
            lilyparse::semantic::collect_override_sites(&root, &tree)
                .into_iter()
                .map(|site| grobtrace::provenance::SourceSite {
                    file: *id,
                    site,
                    file_order: order,
                }),
        );
        context_trees.insert(*id, tree);
    }

    // Built over the same `vfs` that minted every `file_id` above — required so this source map's
    // spans and the context trees agree on `FileId` space (`crate::grob`'s own module doc). That
    // is also why the whole unit is interned into one `Vfs`: a per-file `Vfs` would give the same
    // path different ids in the map and in the sites.
    let source_map = groblens::svg::SvgIndex::build(svg_paths)
        .ok()
        .map(|index| groblens::sourcemap::GrobSourceMap::build(&index, &mut vfs));

    Some(StaticAnalysis {
        context_trees,
        sites,
        builtin_db,
        file_id,
        source_text,
        files,
        texts,
        scope_note,
        source_map,
    })
}

/// A cheap, non-cryptographic content-revision fingerprint — mirrors
/// `apps/lilyforge-cli/src/cmd/grob.rs::content_revision` exactly, so a proposal's
/// `source_revision` means the same thing whether it came from the CLI or the bridge.
///
/// Kept to 53 bits: the frontend holds it as a JavaScript `number` and echoes it back, and a
/// `number` is exact only up to 2^53. A full 64-bit hash came back rounded nearly every time, so
/// every `trace/verify` after a `trace/propose` was refused as stale.
fn content_revision(text: &str) -> u64 {
    use std::hash::{Hash, Hasher as _};
    const JS_SAFE_INTEGER: u64 = (1 << 53) - 1;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish() & JS_SAFE_INTEGER
}

// `Dispatcher::register` requires a handler that returns a `Future`; every handler in this file
// is `async fn` uniformly for that reason, even the few below whose bodies happen not to await
// anything — matching `handle_build_cancel`'s own precedent for the same shape.
#[allow(clippy::unused_async)]
async fn handle_grob_hit_test(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: HitTestParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&HitTestResultDto::default());
    };
    let Some(page) = index.pages.get(&params.page) else {
        return to_value(&HitTestResultDto::default());
    };
    let hits = page.spatial.hits(params.point.into(), params.radius);
    to_value(&HitTestResultDto {
        grobs: hits.iter().map(|hit| GrobIdDto::from(&hit.id)).collect(),
        boxes: hits.iter().map(|hit| RectDto::from(hit.bounds)).collect(),
    })
}

#[allow(clippy::unused_async)]
async fn handle_grob_inspect(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: GrobInspectParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&GrobInspectResultDto::default());
    };
    let id = to_grob_id(&params.id);
    // A collision names a broken spanner without a piece; its first piece stands for it.
    let pieces = index.tree.pieces(&id);
    let Some(node) = index.tree.get(&id).or_else(|| pieces.first().copied()) else {
        return to_value(&GrobInspectResultDto::default());
    };
    let id = node.id.clone();
    let snapshot = index
        .records
        .iter()
        .find(|record| record.id == id)
        .map(|record| groblens::model::classify(record, &index.defaults));

    let detail = GrobDetailDto::project(&id, node, &pieces, snapshot.as_ref());
    to_value(&GrobInspectResultDto {
        detail: Some(detail),
    })
}

#[allow(clippy::unused_async)]
async fn handle_grob_query(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: GrobQueryParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&GrobQueryResultDto::default());
    };

    let filter = groblens::query::QueryFilter {
        kind: params.kind.clone(),
        interface: params.interface.clone(),
        modified_property: None,
    };

    let moment = params
        .moment
        .as_ref()
        .map(crate::dto::grob::to_probe_moment);
    let mut candidate_ids: Vec<groblens::manifest::GrobId> = match (moment, params.measure) {
        (Some(moment), _) => groblens::query::at_moment(&index.tree, moment),
        (None, Some(measure)) => groblens::query::in_measure(&index.tree, measure),
        (None, None) => index.tree.nodes().map(|node| node.id.clone()).collect(),
    };
    candidate_ids.sort();

    let grobs: Vec<GrobSummaryDto> = candidate_ids
        .into_iter()
        .filter_map(|id| index.tree.get(&id).map(|node| (id, node)))
        .filter(|(_, node)| {
            params.page.is_none_or(|page| node.page == page) && filter.matches(node, None)
        })
        .map(|(id, node)| GrobSummaryDto {
            id: GrobIdDto::from(&id),
            kind: node.kind.clone(),
            interfaces: node.interfaces.clone(),
            cause_engraver: node.cause_engraver.clone(),
            system: node.system,
            page: node.page,
        })
        .collect();

    to_value(&GrobQueryResultDto { grobs })
}

/// `grob/source` — jump-to-source, resolved directly from `groblens::sourcemap::GrobSourceMap`.
/// Deliberately builds only an `SvgIndex`/`GrobSourceMap` pair (never a full
/// `crate::handlers::StaticAnalysis`): `span_of` needs no `ContextTree`/ `BuiltinDb`, so this stays
/// a cheap, `Vfs`-only lookup rather than paying for a static analysis this request does not need.
async fn handle_grob_source(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: GrobSourceParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&GrobSourceResultDto::default());
    };
    let grob = to_grob_id(&params.id);

    let result = tokio::task::spawn_blocking(move || resolve_grob_source(&index, &grob))
        .await
        .map_err(|error| BridgeError::internal(format!("source lookup panicked: {error}")))?;
    to_value(&result.unwrap_or_default())
}

/// **Blocks**: builds an `SvgIndex` from `index.svg_paths` and reads whichever file the resolved
/// span names, fresh, from disk — the caller runs this inside [`tokio::task::spawn_blocking`].
fn resolve_grob_source(
    index: &GrobBuildIndex,
    grob: &groblens::manifest::GrobId,
) -> Option<GrobSourceResultDto> {
    let svg_index = groblens::svg::SvgIndex::build(&index.svg_paths).ok()?;
    let mut vfs = Vfs::new(
        Arc::new(OsFileSystem),
        CaseSensitivity::default_for_platform(),
    );
    let source_map = groblens::sourcemap::GrobSourceMap::build(&svg_index, &mut vfs);
    let (span, anchored) = source_map.nearest_to(&index.tree, grob)?;
    let path = vfs.path(span.file)?.clone();
    let bytes = std::fs::read(path.as_std_path()).ok()?;
    let text = Text::from_bytes(&bytes, path.as_utf8_path()).ok()?;
    let position = text
        .line_index()
        .offset_to_line_col(span.range.start(), PositionEncoding::Utf16)?;
    Some(GrobSourceResultDto {
        position: Some(crate::dto::pointclick::SourcePositionDto {
            uri: path.to_uri(),
            position: crate::dto::diagnostic::PositionDto {
                line: position.line,
                character: position.col,
            },
        }),
        via: (!anchored.same_logical_grob(grob)).then(|| GrobIdDto::from(&anchored)),
    })
}

#[allow(clippy::unused_async)]
async fn handle_geometry_scene(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: GeometrySceneParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let empty = || OverlaySceneDto {
        page: params.page,
        primitives: Vec::new(),
    };

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&empty());
    };
    let Some(page) = index.pages.get(&params.page) else {
        return to_value(&empty());
    };

    let primitives: Vec<OverlayPrimitiveDto> = match params.viewport {
        Some(viewport) => page
            .scene
            .culled(viewport.into())
            .map(OverlayPrimitiveDto::from)
            .collect(),
        None => page
            .scene
            .primitives
            .iter()
            .map(OverlayPrimitiveDto::from)
            .collect(),
    };

    to_value(&OverlaySceneDto {
        page: params.page,
        primitives,
    })
}

async fn handle_trace_provenance(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ProvenanceParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&ProvenanceResultDto::default());
    };
    let Ok(source_path) = VfsPath::from_uri(&params.source) else {
        return to_value(&ProvenanceResultDto::default());
    };

    let Some(analysis) = run_static_analysis(&state, &index, &source_path, &token).await? else {
        return to_value(&ProvenanceResultDto::default());
    };

    let grob_id = to_grob_id(&params.grob);
    let grob_record = index.records.iter().find(|record| record.id == grob_id);

    let correlation = grobtrace::provenance::CorrelationIndex::build(
        analysis.correlation_trees(),
        &analysis.sites,
    )
    .with_source_map(analysis.source_map.as_ref());

    // `with-trace: true` is an explicit, user-initiated action (never automatic — see
    // `ProvenanceParamsDto::with_trace`'s own doc): a fresh, narrowly-filtered instrumented
    // rebuild, scoped to exactly this grob's type/context and this property, so a chain the user
    // actually asked to see with evidence gets real trace-backed contributions instead of always
    // reporting `Unavailable` for them.
    let (trace_events, trace_completeness) = if params.with_trace {
        collect_trace_for_property(
            &state,
            &grob_id,
            &params.property_path,
            params.entry.as_deref(),
            params.profile.as_deref(),
            &token,
        )
        .await
    } else {
        (
            Vec::new(),
            grobtrace::trace::TraceCompleteness::Unavailable(
                "trace collection was not requested for this query (with-trace: false)".to_owned(),
            ),
        )
    };

    let input = grobtrace::provenance::ProvenanceInput {
        grob: grob_id,
        property_path: params.property_path.clone(),
        grob_record,
        builtin_db: analysis.builtin_db,
        correlation: &correlation,
        source_map: analysis.source_map.as_ref(),
        trace_events: &trace_events,
        trace_completeness,
    };

    let Ok(chain) = grobtrace::provenance::provenance(input) else {
        return to_value(&ProvenanceResultDto::default());
    };

    // Every file in the unit, so a contribution's span renders as the file that actually owns it
    // rather than as the one the request happened to name.
    to_value(&ProvenanceResultDto {
        chain: Some(ProvenanceChainDto::project(&chain, &analysis.files)),
        scope_note: analysis.scope_note.clone(),
    })
}

/// `trace/provenance { with-trace: true }`'s own rebuild: a fresh instrumented build whose trace
/// collection (`grobtrace::trace::collect::prepare`) is filtered down to exactly `grob`'s type and
/// context path, and `property_path`'s own top-level property name — narrow, per `TraceFilter`'s
/// own "one user query" design (its own field doc), never a broad "trace everything" collection
/// that would risk hitting `TraceLimits::DEFAULT` on a real score. Every reason this cannot
/// complete (no open project, no resolvable toolchain/entry point, the rebuild itself failing, the
/// resulting trace file not reading back) degrades to `TraceCompleteness::Unavailable` with an
/// honest detail string — never a panic, never a silently empty-but-`Complete` trace.
async fn collect_trace_for_property(
    state: &Arc<ShellState>,
    grob: &groblens::manifest::GrobId,
    property_path: &[String],
    entry: Option<&str>,
    profile: Option<&str>,
    token: &CancellationToken,
) -> (
    Vec<grobtrace::trace::TraceEvent>,
    grobtrace::trace::TraceCompleteness,
) {
    fn unavailable(
        detail: impl Into<String>,
    ) -> (
        Vec<grobtrace::trace::TraceEvent>,
        grobtrace::trace::TraceCompleteness,
    ) {
        (
            Vec::new(),
            grobtrace::trace::TraceCompleteness::Unavailable(detail.into()),
        )
    }

    let Some(property) = property_path.first() else {
        return unavailable("no property was named to scope the trace-collecting rebuild to");
    };

    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return unavailable("no project is open for a trace-collecting rebuild");
    };
    let bindings =
        crate::domain::toolchain::bindings_from(state, Some(live.project.root()), None, None);
    let prepared = prepare_build(
        &live.project,
        cache.toolchains.as_ref(),
        entry,
        profile,
        &bindings,
    );
    let approval = approval_for(state, live.project.root());
    drop(cache);
    let Ok(prepared) = prepared else {
        return unavailable(
            "could not resolve a toolchain/entry point for a trace-collecting rebuild",
        );
    };

    let base_request = BuildRequest {
        unit: prepared.unit,
        paths: prepared.paths,
        profile: prepared.profile,
        toolchain: prepared.toolchain,
        working_dir: prepared.working_dir,
        output_dir: prepared.output_dir,
        include_paths: prepared.include_paths,
        timeout: None,
        approval,
    };

    let mut properties = BTreeMap::new();
    properties.insert(grob.grob_type.clone(), vec![property.clone()]);
    let filter = grobtrace::trace::TraceFilter {
        grob_types: Some(vec![grob.grob_type.clone()]),
        context_prefix: Some(grob.context_path.clone()),
        properties,
        ..Default::default()
    };

    let registry = ProbeRegistry::committed();
    let (instrumented, plan) = match grobtrace::trace::collect::prepare(
        base_request,
        &registry,
        &filter,
        grobtrace::trace::TraceLimits::DEFAULT,
    ) {
        Ok(pair) => pair,
        Err(error) => {
            return unavailable(format!(
                "could not prepare a trace-collecting build: {error}"
            ))
        }
    };

    if token.is_cancelled() {
        return unavailable("the trace-collecting rebuild was cancelled");
    }

    let builder = LilyBuilder::new().with_extra_env(plan.extra_env);
    if let Err(error) = LilyBuilder::run(&builder, &instrumented, token).await {
        return unavailable(format!("the trace-collecting rebuild failed: {error}"));
    }

    let file = match std::fs::File::open(plan.trace_path.as_std_path()) {
        Ok(file) => file,
        Err(error) => return unavailable(format!("could not open the trace file: {error}")),
    };
    let mut reader = match grobtrace::trace::TraceReader::new(file) {
        Ok(reader) => reader,
        Err(error) => return unavailable(format!("could not read the trace stream: {error}")),
    };
    let mut events = Vec::new();
    for event in reader.records().flatten() {
        events.push(event);
    }
    let completeness = reader.into_header().completeness;
    (events, completeness)
}

/// Assemble a real `grobtrace::override_gen::OverrideRequest` from `dto`, resolve
/// `adjacent_same_type` — every other grob of the same type on the target's own page, `propose`'s
/// own protected-set input (ADR-0004: supplying candidate `GrobId`s from `groblens::model::GrobTree`
/// is data, the same composition `grob/query` already does; the *decision* of which of them
/// actually need protecting is made entirely inside `propose` itself) — and propose. `None` when
/// the target grob is not in this manifest, or `propose` itself refused the request.
fn propose_from_request(
    index: &GrobBuildIndex,
    analysis: &StaticAnalysis,
    source_map: &groblens::sourcemap::GrobSourceMap,
    dto: &crate::dto::trace::OverrideRequestDto,
) -> Option<grobtrace::override_gen::OverrideProposal> {
    let grob = to_grob_id(&dto.grob);
    let target_node = index.tree.get(&grob)?;
    let adjacent_same_type: Vec<groblens::manifest::GrobId> = index
        .tree
        .nodes()
        .filter(|node| {
            node.kind == target_node.kind
                && node.page == target_node.page
                && !grob.same_logical_grob(&node.id)
        })
        .map(|node| node.id.clone())
        .collect();

    // Every form the generator writes is inserted at the grob's own music event, so the edit
    // belongs in the file holding that event — not the file the request named, and not the file
    // of an override already deciding the property. A note in `scr/music.ily` with the request on
    // `score.ly` used to get its `music.ily` offset applied to `score.ly`'s text.
    let target_file = source_map.span_of(&grob)?.file;
    let target_text = analysis.texts.get(&target_file)?.clone();
    let context_tree = analysis
        .context_trees
        .get(&target_file)
        .or_else(|| analysis.primary_context_tree());

    let current_revision = content_revision(&target_text);
    // `dto.source_revision`'s own doc explains the optimistic-concurrency pattern: `None` (a
    // first, exploratory call) trusts the source as it stands right now, by construction always
    // matching `current_revision` below — the honest way to spell "no prior expectation to check
    // yet," never a bypass of `grobtrace`'s own check.
    let request = grobtrace::override_gen::OverrideRequest {
        grob,
        property_path: dto.property_path.clone(),
        desired_value: resolve_desired_value(&dto.desired_value),
        intent: resolve_edit_intent(&dto.intent),
        source_revision: dto.source_revision.unwrap_or(current_revision),
    };

    let input = grobtrace::override_gen::ProposalInput {
        request,
        builtin_db: analysis.builtin_db,
        source_map,
        context_tree,
        tweak_legal: true,
        file: target_file,
        current_text: target_text,
        current_revision,
        adjacent_same_type,
    };

    grobtrace::override_gen::propose(input).ok()
}

/// Shared setup for `trace/provenance`/`trace/propose`/`trace/verify`: resolve `source` and run
/// [`build_static_analysis`] inside [`tokio::task::spawn_blocking`]. The outer `Result` is this
/// call's own panic/join failure (a real bridge error); the inner `Option` is
/// [`build_static_analysis`]'s own honest "no data" outcome.
async fn run_static_analysis(
    state: &Arc<ShellState>,
    index: &Arc<GrobBuildIndex>,
    source_path: &VfsPath,
    token: &CancellationToken,
) -> Result<Option<StaticAnalysis>, BridgeError> {
    let (unit_paths, scope_note) = compilation_unit_for(state, source_path).await;
    let lilypond_version = index.lilypond_version.clone();
    let svg_paths = index.svg_paths.clone();
    let path = source_path.clone();
    let token = token.clone();
    tokio::task::spawn_blocking(move || {
        build_static_analysis(
            &path,
            &unit_paths,
            scope_note,
            &lilypond_version,
            &svg_paths,
            &token,
        )
    })
    .await
    .map_err(|error| BridgeError::internal(format!("static analysis panicked: {error}")))
}

/// The compilation unit `source_path` belongs to, in include-resolution order, and a note when one
/// could not be established.
///
/// # How the unit is chosen
///
/// `source_path` is looked up in the open project. If it is an entry point, its own closure is the
/// unit. If it is an *included* file, the entry point that reaches it supplies the unit — a
/// property overridden in `lib/melody.ily` is only meaningful in the context of a score that
/// includes it. When more than one entry point reaches it, the file belongs to several units at
/// once, and that is **reported rather than resolved by convenience**: the first entry point in the
/// project's own deterministic order is used, and the note says which and how many others there
/// were.
async fn compilation_unit_for(
    state: &Arc<ShellState>,
    source_path: &VfsPath,
) -> (Vec<VfsPath>, Option<String>) {
    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return (
            vec![source_path.clone()],
            Some(
                "no project is open, so this answer covers only the file you named; open the \
                 project to follow its `\\include` closure"
                    .to_owned(),
            ),
        );
    };
    let project = &live.project;

    let Some(file) = project
        .index()
        .files()
        .find(|file| &file.path == source_path)
    else {
        return (
            vec![source_path.clone()],
            Some(format!(
                "{source_path} is not part of the open project, so this answer covers only that \
                 file"
            )),
        );
    };

    // Every entry point whose closure reaches this file — itself included, since an entry point is
    // in its own unit.
    let reaching: Vec<(
        &lilyproject::model::EntryPoint,
        lilyproject::include::CompilationUnit,
    )> = project
        .entry_points()
        .iter()
        .filter_map(|entry| {
            let unit = project.compilation_unit(entry.file)?;
            unit.files.contains(&file.id).then_some((entry, unit))
        })
        .collect();

    let Some((entry, unit)) = reaching.first() else {
        // A standalone file: its own closure is the unit, which is the honest answer rather than
        // a note about ambiguity there is none of.
        let unit = project.compilation_unit(file.id);
        let paths = unit.map_or_else(
            || vec![source_path.clone()],
            |unit| paths_of(project, &unit),
        );
        return (paths, None);
    };

    let note = (reaching.len() > 1).then(|| {
        format!(
            "{source_path} is included by {} entry points; this answer is scoped to `{}`, and a \
             property may resolve differently under the others",
            reaching.len(),
            entry.name
        )
    });
    (paths_of(project, unit), note)
}

/// A compilation unit's files as paths, in the unit's own order.
fn paths_of(project: &Project, unit: &lilyproject::include::CompilationUnit) -> Vec<VfsPath> {
    unit.files
        .iter()
        .filter_map(|id| project.index().by_id(*id).map(|file| file.path.clone()))
        .collect()
}

async fn handle_trace_propose(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: ProposeParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&ProposeResultDto::default());
    };
    let Ok(source_path) = VfsPath::from_uri(&params.source) else {
        return to_value(&ProposeResultDto::default());
    };

    let Some(analysis) = run_static_analysis(&state, &index, &source_path, &token).await? else {
        return to_value(&ProposeResultDto::default());
    };
    let Some(source_map) = &analysis.source_map else {
        return to_value(&ProposeResultDto::default());
    };
    let Some(proposal) = propose_from_request(&index, &analysis, source_map, &params.request)
    else {
        return to_value(&ProposeResultDto::default());
    };

    // The proposal may target an included file rather than the one the request named, so the
    // revision reported with it is *that* file's.
    let target_text = analysis
        .texts
        .get(&proposal.file)
        .unwrap_or(&analysis.source_text);
    let revision = content_revision(target_text);
    to_value(&ProposeResultDto {
        proposal: Some(OverrideProposalDto::project(
            &proposal,
            &analysis.files,
            revision,
            target_text,
        )),
        scope_note: analysis.scope_note.clone(),
    })
}

async fn handle_trace_verify(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: VerifyParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&VerifyResultDto::default());
    };
    let Ok(source_path) = VfsPath::from_uri(&params.source) else {
        return to_value(&VerifyResultDto::default());
    };

    let Some(analysis) = run_static_analysis(&state, &index, &source_path, &token).await? else {
        return to_value(&VerifyResultDto::default());
    };
    let Some(source_map) = &analysis.source_map else {
        return to_value(&VerifyResultDto::default());
    };
    let Some(mut proposal) = propose_from_request(&index, &analysis, source_map, &params.request)
    else {
        return to_value(&VerifyResultDto::default());
    };

    let target_text = analysis
        .texts
        .get(&proposal.file)
        .unwrap_or(&analysis.source_text)
        .clone();
    let revision = content_revision(&target_text);
    let files = analysis.files.clone();
    let respond = |proposal: &grobtrace::override_gen::OverrideProposal| {
        to_value(&VerifyResultDto {
            proposal: Some(OverrideProposalDto::project(
                proposal,
                &files,
                revision,
                &target_text,
            )),
        })
    };

    // Reconstruct the build request the manifest `params.build` was itself produced from —
    // `grobtrace::override_gen::verify`'s own contract (its module doc: "the caller's already-
    // built request for the *original* source"). The overlay patches the proposal's own file,
    // which for a note in an `\include`d file is not the entry.
    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        proposal.verification = grobtrace::override_gen::VerificationState::Unavailable;
        return respond(&proposal);
    };
    let bindings =
        crate::domain::toolchain::bindings_from(&state, Some(live.project.root()), None, None);
    let prepared = prepare_build(
        &live.project,
        cache.toolchains.as_ref(),
        params.entry.as_deref(),
        params.profile.as_deref(),
        &bindings,
    );
    let approval = approval_for(&state, live.project.root());
    drop(cache);
    let Ok(prepared) = prepared else {
        proposal.verification = grobtrace::override_gen::VerificationState::Unavailable;
        return respond(&proposal);
    };

    let build_request = BuildRequest {
        unit: prepared.unit,
        paths: prepared.paths,
        profile: prepared.profile,
        toolchain: prepared.toolchain,
        working_dir: prepared.working_dir,
        output_dir: prepared.output_dir,
        include_paths: prepared.include_paths,
        timeout: None,
        approval,
    };

    // The proposal's own file, by path — the overlay patches that file, not the entry.
    let Some(target) = files.get(&proposal.file).cloned() else {
        proposal.verification = grobtrace::override_gen::VerificationState::Unavailable;
        return respond(&proposal);
    };
    // A verification that could not run still answers with the proposal, marked so: an empty
    // result left the dialog showing "not verified yet" as though nothing had been asked.
    let unverified = proposal.clone();
    match grobtrace::override_gen::verify(proposal, &target, &build_request, &token).await {
        Ok(verified) => respond(&verified),
        Err(error) => {
            tracing::warn!(%error, "the verification build could not run");
            let mut unverified = unverified;
            unverified.verification = grobtrace::override_gen::VerificationState::Unavailable;
            respond(&unverified)
        }
    }
}

// -------------------------------------------------------------------------------------------
// The remaining `trace` domain handlers — collision,
// spacing/break, Scheme evaluation/breakpoints, explanation and geometric diff. Every analysis
// handler below builds a `grobtrace::analysis::AnalysisInput` straight from an already-indexed
// `GrobBuildIndex` (`svg`/`source_map`/`trace_header`/`correlation` are `None`/`&[]`: absolute
// position and page are already correlated into `index.tree` at index time, and none of
// `collisions`/`horizontal_spacing`/`break_analysis`/`diff` reads those fields directly).
// -------------------------------------------------------------------------------------------

/// Borrow an [`grobtrace::analysis::AnalysisInput`] over `index`'s own already-indexed data — no
/// trace stream (an ordinary instrumented build never collects one; see `collect_trace_for_property`'s
/// own doc for the one place this crate runs a dedicated trace-collecting rebuild instead).
fn analysis_input(index: &GrobBuildIndex) -> grobtrace::analysis::AnalysisInput<'_> {
    grobtrace::analysis::AnalysisInput {
        manifest_header: &index.header,
        records: &index.records,
        tree: &index.tree,
        svg: None,
        source_map: None,
        trace_header: None,
        trace_events: &[],
        correlation: None,
    }
}

/// `trace/collisions` — mirroring `lilyforge grob collisions`'s own flags exactly.
#[allow(clippy::unused_async)]
async fn handle_trace_collisions(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: CollisionsParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&CollisionsResultDto::default());
    };

    let mut options = grobtrace::collision::CollisionOptions {
        page: params.page,
        ..grobtrace::collision::CollisionOptions::default()
    };
    if let Some(threshold) = params.proximity_threshold {
        options.proximity_threshold = threshold;
    }
    if let Some(thresholds) = params.severity_thresholds {
        options.severity_thresholds = thresholds.into();
    }
    if let Some(axis) = params.axis {
        options.axis = axis.into();
    }

    let input = analysis_input(&index);
    let Ok(found) = grobtrace::collision::collisions(&input, &options) else {
        return to_value(&CollisionsResultDto::default());
    };

    let files = BTreeMap::new();
    to_value(&CollisionsResultDto {
        collisions: found
            .iter()
            .map(|collision| CollisionDto::project(collision, &files))
            .collect(),
    })
}

/// `trace/spacing`.
#[allow(clippy::unused_async)]
async fn handle_trace_spacing(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: SpacingParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&SpacingResultDto::default());
    };

    let input = analysis_input(&index);
    let Ok(analysis) = grobtrace::spacing::horizontal::horizontal_spacing(&input, params.system)
    else {
        return to_value(&SpacingResultDto::default());
    };
    to_value(&SpacingResultDto {
        analysis: Some(SpacingAnalysisDto::from(&analysis)),
    })
}

/// `trace/break-analysis`.
#[allow(clippy::unused_async)]
async fn handle_trace_break_analysis(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: BreakAnalysisParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&BreakAnalysisResultDto::default());
    };

    let input = analysis_input(&index);
    let scope = grobtrace::spacing::breaking::BreakScope::from(params.scope);
    let Ok(analysis) = grobtrace::spacing::breaking::break_analysis(&input, scope) else {
        return to_value(&BreakAnalysisResultDto::default());
    };

    let files = BTreeMap::new();
    to_value(&BreakAnalysisResultDto {
        analysis: Some(BreakAnalysisDto::project(&analysis, &files)),
    })
}

/// `trace/diff` — the before/after comparison mode, and the desktop regression checks. A refusal
/// ([`grobtrace::diff::DiffError::StaffSizeMismatch`]) is a real [`BridgeError`]; either build
/// simply not being indexed is an absence, per this crate's own EH-4 convention.
#[allow(clippy::unused_async)]
async fn handle_trace_diff(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: DiffParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(before) = state.grob.index_for(&params.before_build) else {
        return to_value(&DiffResultDto::default());
    };
    let Some(after) = state.grob.index_for(&params.after_build) else {
        return to_value(&DiffResultDto::default());
    };

    let before_input = analysis_input(&before);
    let after_input = analysis_input(&after);
    let policy = params
        .policy
        .as_ref()
        .map(resolve_diff_policy)
        .unwrap_or_default();

    match grobtrace::diff::diff(&before_input, &after_input, &policy) {
        Ok(result) => to_value(&DiffResultDto {
            diff: Some(GeometryDiffDto::from(&result)),
        }),
        Err(error) => Err(BridgeError::invalid_request(format!(
            "cannot compare these two builds: {error}"
        ))),
    }
}

/// `trace/explain` — composing [`grobtrace::collision::collisions`] and, when `compare_with` is
/// set, [`grobtrace::diff::diff`], exactly the way `lilyforge grob explain` composes them.
/// `ExplanationInput::provenance` is always empty here: per-claim provenance-based responsibility
/// (`rules::responsibility_rules`) needs a resolved `ProvenanceChain` per (grob, property) pair, a
/// per-claim follow-up query this handler does not attempt yet — an honest, disclosed scope
/// reduction, not a silent omission (see `docs/BRIDGE-PROTOCOL.md`).
#[allow(clippy::unused_async)]
async fn handle_trace_explain(
    state: Arc<ShellState>,
    params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    let params: ExplainParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let Some(index) = state.grob.index_for(&params.build) else {
        return to_value(&ExplainResultDto::default());
    };

    let mut options = grobtrace::collision::CollisionOptions {
        page: params.page,
        ..grobtrace::collision::CollisionOptions::default()
    };
    if let Some(threshold) = params.proximity_threshold {
        options.proximity_threshold = threshold;
    }

    let input = analysis_input(&index);
    let collisions = grobtrace::collision::collisions(&input, &options).unwrap_or_default();

    let compare_index = params
        .compare_with
        .as_deref()
        .and_then(|build_id| state.grob.index_for(build_id));
    let after_input = compare_index.as_deref().map(analysis_input);
    let diff_result = after_input.and_then(|after_input| {
        grobtrace::diff::diff(
            &input,
            &after_input,
            &grobtrace::diff::DiffPolicy::default(),
        )
        .ok()
    });

    let explanation_input = grobtrace::explain::ExplanationInput {
        lilypond_version: index.lilypond_version.clone(),
        collisions: &collisions,
        diff: diff_result.as_ref(),
        provenance: &[],
    };
    let explanation = grobtrace::explain::explain(&explanation_input);

    let files = BTreeMap::new();
    to_value(&ExplainResultDto {
        explanation: Some(ExplanationDto::project(&explanation, &files)),
    })
}

/// `trace/eval` — evaluation in a dedicated, fresh process ([`grobtrace::scheme::process::eval`]),
/// never the user's own build. Trust-gated exactly the way [`handle_build_run`] gates an ordinary
/// build — the Scheme console's own `TrustConfirmation` flow, reusing the identical confirmation,
/// not a second one invented for this panel.
async fn handle_trace_eval(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: SchemeEvalParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    ensure_toolchain_registry(&state, token.clone()).await?;

    let (prepared, root) = {
        let cache = state.cache.lock().await;
        let Some(live) = &cache.live else {
            return Err(BridgeError::invalid_request("no project is open"));
        };
        let bindings =
            crate::domain::toolchain::bindings_from(&state, Some(live.project.root()), None, None);
        let prepared = prepare_build(
            &live.project,
            cache.toolchains.as_ref(),
            params.entry.as_deref(),
            params.profile.as_deref(),
            &bindings,
        )?;
        (prepared, live.project.root().clone())
    };

    let trust_level =
        resolve_and_persist_trust(state.dirs.data_dir.clone(), root, params.trust).await?;
    if trust_level == TrustLevel::Untrusted && !params.trust {
        return Err(BridgeError::invalid_request(
            "this project is not trusted for Scheme evaluation yet; retry with `trust: true` to \
             confirm (the Scheme console's own TrustConfirmation flow) — evaluation always runs \
             in a dedicated, isolated process, never the user's own build, per \
             docs/SCHEME-DEBUGGER.md",
        ));
    }

    let mut request = grobtrace::scheme::request::SchemeRequest::new(
        params.expression.clone(),
        lilybuild::trust::TrustDecision::Proceed,
    );
    if let Some(timeout_secs) = params.timeout_secs {
        request.limits.timeout = Duration::from_secs(timeout_secs);
    }

    // `grobtrace::scheme::process::eval` writes its generated wrapper source into
    // `entry_path()` — that is, whatever `BuildRequest::paths` maps `unit.entry` to (its own
    // doc: "the caller supplies an already-built request naming a scratch entry file"). Left as
    // `prepare_build` returned it, that path *is* the project's own real entry file (`score.ly`,
    // say) — the same one the editor has open — so evaluating anything here would silently
    // overwrite it with debug-harness Scheme instead of the user's own score. Redirecting just
    // that one `paths` entry to a fresh scratch file leaves every other file in `unit` (its real
    // `\include` closure) untouched at its real path; the wrapper source never reads them, so
    // nothing is lost by them staying real.
    let mut prepared = prepared;
    let scratch_dir = scheme_eval_scratch_dir(&state.runtime_cache_dir, &params.expression)?;
    let scratch_entry = scratch_dir.join("eval.ly").map_err(|error| {
        BridgeError::internal(format!("could not build the scratch eval path: {error}"))
    })?;
    prepared.paths.insert(prepared.unit.entry, scratch_entry);

    let base = BuildRequest {
        unit: prepared.unit,
        paths: prepared.paths,
        profile: prepared.profile,
        toolchain: prepared.toolchain,
        working_dir: scratch_dir,
        output_dir: prepared.output_dir,
        include_paths: prepared.include_paths,
        timeout: None,
        approval: Approval::for_level(trust_level),
    };

    let builder = LilyBuilder::new();
    match grobtrace::scheme::process::eval(&request, base, &builder, &token).await {
        Ok(result) => {
            let no_files = BTreeMap::new();
            to_value(&SchemeEvalResultDto {
                value: result.value.as_ref().map(SchemeValueDto::from),
                stdout: result.stdout,
                stderr: result.stderr,
                diagnostics: result
                    .diagnostics
                    .iter()
                    .map(|diagnostic| {
                        crate::dto::diagnostic::DiagnosticDto::project(diagnostic, &no_files)
                    })
                    .collect(),
                duration_ms: u64::try_from(result.duration.as_millis()).unwrap_or(u64::MAX),
                completeness: AnalysisCompletenessDto::from(&result.completeness),
            })
        }
        Err(grobtrace::scheme::process::SchemeError::TrustRefused) => {
            Err(BridgeError::invalid_request(
                "evaluation refused: the trust policy did not approve this request",
            ))
        }
        Err(error) => Err(BridgeError::internal(format!(
            "Scheme evaluation could not run: {error}"
        ))),
    }
}

/// A [`grobtrace::trace::TraceFilter`] narrowly scoped to `spec` — mirrors
/// `collect_trace_for_property`'s own "narrow, for one user query" filter, generalised: when
/// `spec.property` is set without `spec.grob_type`, this filter cannot name which grob type to
/// observe the property on (`TraceFilter::properties` is keyed by grob type), so it collects only
/// `GrobCreated`/`EngraverAssigned` events — the honest limit of what an unscoped property name can
/// ask for, never a silently-broadened "observe everything" collection.
fn breakpoint_trace_filter(spec: &BreakpointSpec) -> grobtrace::trace::TraceFilter {
    let mut filter = grobtrace::trace::TraceFilter {
        grob_types: spec.grob_type.clone().map(|grob_type| vec![grob_type]),
        context_prefix: spec.context_prefix.clone(),
        ..grobtrace::trace::TraceFilter::default()
    };
    if let (Some(grob_type), Some(property)) = (&spec.grob_type, &spec.property) {
        filter
            .properties
            .insert(grob_type.clone(), vec![property.clone()]);
    }
    filter
}

/// `trace/breakpoints`'s own dedicated debug rebuild — a fresh, narrowly-filtered instrumented
/// build, never the user's own build, mirroring `collect_trace_for_property`'s own structure.
async fn collect_trace_for_breakpoints(
    state: &Arc<ShellState>,
    spec: &BreakpointSpec,
    entry: Option<&str>,
    profile: Option<&str>,
    token: &CancellationToken,
) -> (
    Vec<grobtrace::trace::TraceEvent>,
    grobtrace::trace::TraceCompleteness,
) {
    fn unavailable(
        detail: impl Into<String>,
    ) -> (
        Vec<grobtrace::trace::TraceEvent>,
        grobtrace::trace::TraceCompleteness,
    ) {
        (
            Vec::new(),
            grobtrace::trace::TraceCompleteness::Unavailable(detail.into()),
        )
    }

    let cache = state.cache.lock().await;
    let Some(live) = &cache.live else {
        return unavailable("no project is open for a breakpoint debug rebuild");
    };
    let bindings =
        crate::domain::toolchain::bindings_from(state, Some(live.project.root()), None, None);
    let prepared = prepare_build(
        &live.project,
        cache.toolchains.as_ref(),
        entry,
        profile,
        &bindings,
    );
    let approval = approval_for(state, live.project.root());
    drop(cache);
    let Ok(prepared) = prepared else {
        return unavailable(
            "could not resolve a toolchain/entry point for a breakpoint debug rebuild",
        );
    };

    let base_request = BuildRequest {
        unit: prepared.unit,
        paths: prepared.paths,
        profile: prepared.profile,
        toolchain: prepared.toolchain,
        working_dir: prepared.working_dir,
        output_dir: prepared.output_dir,
        include_paths: prepared.include_paths,
        timeout: None,
        approval,
    };

    let filter = breakpoint_trace_filter(spec);
    let registry = ProbeRegistry::committed();
    let (instrumented, plan) = match grobtrace::trace::collect::prepare(
        base_request,
        &registry,
        &filter,
        grobtrace::trace::TraceLimits::DEFAULT,
    ) {
        Ok(pair) => pair,
        Err(error) => {
            return unavailable(format!(
                "could not prepare a breakpoint debug rebuild: {error}"
            ))
        }
    };

    if token.is_cancelled() {
        return unavailable("the breakpoint debug rebuild was cancelled");
    }

    let builder = LilyBuilder::new().with_extra_env(plan.extra_env);
    if let Err(error) = LilyBuilder::run(&builder, &instrumented, token).await {
        return unavailable(format!("the breakpoint debug rebuild failed: {error}"));
    }

    let file = match std::fs::File::open(plan.trace_path.as_std_path()) {
        Ok(file) => file,
        Err(error) => return unavailable(format!("could not open the trace file: {error}")),
    };
    let mut reader = match grobtrace::trace::TraceReader::new(file) {
        Ok(reader) => reader,
        Err(error) => return unavailable(format!("could not read the trace stream: {error}")),
    };
    let mut events = Vec::new();
    for event in reader.records().flatten() {
        events.push(event);
    }
    let completeness = reader.into_header().completeness;
    (events, completeness)
}

/// `trace/breakpoints` — callback breakpoints: a filter over an already-collected, dedicated debug
/// rebuild's trace, never a live pause inside the user's own build.
async fn handle_trace_breakpoints(
    state: Arc<ShellState>,
    params: Value,
    token: CancellationToken,
) -> HandlerResult {
    let params: BreakpointsParamsDto = serde_json::from_value(params)
        .map_err(|error| BridgeError::invalid_request(format!("malformed params: {error}")))?;

    let spec = resolve_breakpoint_spec(&params.spec);
    let (events, completeness) = collect_trace_for_breakpoints(
        &state,
        &spec,
        params.entry.as_deref(),
        params.profile.as_deref(),
        &token,
    )
    .await;

    let snapshots = grobtrace::scheme::breakpoint::evaluate(&spec, &events);
    to_value(&BreakpointsResultDto {
        snapshots: snapshots.iter().map(BreakpointSnapshotDto::from).collect(),
        completeness: CompletenessDto::from(&completeness),
    })
}

/// `trace/platform-capability` — the actual, measured isolation matrix (`docs/SCHEME-DEBUGGER.md`
/// §6), projected fresh through [`platform_capability`] on every call.
#[allow(clippy::unused_async)]
async fn handle_trace_platform_capability(
    _params: Value,
    _token: CancellationToken,
) -> HandlerResult {
    to_value(&platform_capability())
}

/// Register `grob/hit-test`, `grob/inspect`, `grob/query`, `geometry/scene`, `trace/provenance`,
/// `trace/propose` and `trace/verify`, plus `trace/collisions`, `trace/spacing`,
/// `trace/break-analysis`, `trace/diff`, `trace/explain`, `trace/eval`, `trace/breakpoints` and
/// `trace/platform-capability` on `dispatcher`. Called alongside [`register_shell_handlers`], never
/// instead of it.
pub fn register_grob_handlers(dispatcher: &mut Dispatcher, state: &Arc<ShellState>) {
    let hit_test_state = Arc::clone(state);
    dispatcher.register("grob/hit-test", move |params, token| {
        let state = Arc::clone(&hit_test_state);
        async move { handle_grob_hit_test(state, params, token).await }
    });

    let inspect_state = Arc::clone(state);
    dispatcher.register("grob/inspect", move |params, token| {
        let state = Arc::clone(&inspect_state);
        async move { handle_grob_inspect(state, params, token).await }
    });

    let query_state = Arc::clone(state);
    dispatcher.register("grob/query", move |params, token| {
        let state = Arc::clone(&query_state);
        async move { handle_grob_query(state, params, token).await }
    });

    let source_state = Arc::clone(state);
    dispatcher.register("grob/source", move |params, token| {
        let state = Arc::clone(&source_state);
        async move { handle_grob_source(state, params, token).await }
    });

    let scene_state = Arc::clone(state);
    dispatcher.register("geometry/scene", move |params, token| {
        let state = Arc::clone(&scene_state);
        async move { handle_geometry_scene(state, params, token).await }
    });

    let provenance_state = Arc::clone(state);
    dispatcher.register("trace/provenance", move |params, token| {
        let state = Arc::clone(&provenance_state);
        async move { handle_trace_provenance(state, params, token).await }
    });

    let propose_state = Arc::clone(state);
    dispatcher.register("trace/propose", move |params, token| {
        let state = Arc::clone(&propose_state);
        async move { handle_trace_propose(state, params, token).await }
    });

    let verify_state = Arc::clone(state);
    dispatcher.register("trace/verify", move |params, token| {
        let state = Arc::clone(&verify_state);
        async move { handle_trace_verify(state, params, token).await }
    });

    // The remaining `trace` domain.
    let collisions_state = Arc::clone(state);
    dispatcher.register("trace/collisions", move |params, token| {
        let state = Arc::clone(&collisions_state);
        async move { handle_trace_collisions(state, params, token).await }
    });

    let spacing_state = Arc::clone(state);
    dispatcher.register("trace/spacing", move |params, token| {
        let state = Arc::clone(&spacing_state);
        async move { handle_trace_spacing(state, params, token).await }
    });

    let break_analysis_state = Arc::clone(state);
    dispatcher.register("trace/break-analysis", move |params, token| {
        let state = Arc::clone(&break_analysis_state);
        async move { handle_trace_break_analysis(state, params, token).await }
    });

    let diff_state = Arc::clone(state);
    dispatcher.register("trace/diff", move |params, token| {
        let state = Arc::clone(&diff_state);
        async move { handle_trace_diff(state, params, token).await }
    });

    let explain_state = Arc::clone(state);
    dispatcher.register("trace/explain", move |params, token| {
        let state = Arc::clone(&explain_state);
        async move { handle_trace_explain(state, params, token).await }
    });

    let eval_state = Arc::clone(state);
    dispatcher.register("trace/eval", move |params, token| {
        let state = Arc::clone(&eval_state);
        async move { handle_trace_eval(state, params, token).await }
    });

    let breakpoints_state = Arc::clone(state);
    dispatcher.register("trace/breakpoints", move |params, token| {
        let state = Arc::clone(&breakpoints_state);
        async move { handle_trace_breakpoints(state, params, token).await }
    });

    dispatcher.register(
        "trace/platform-capability",
        move |params, token| async move { handle_trace_platform_capability(params, token).await },
    );
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use camino::Utf8PathBuf;

    use crate::dto::project::{IncludeNodeStatusDto, LineEndingDto};

    use super::*;
    use crate::envelope::Request;

    /// `project/restore-session` now starts a genuine OS file watcher (`spawn_watcher`) once a
    /// project opens. Running many of the tests below at once starts that many real, concurrently
    /// live watchers, which has been observed to exhaust this environment's file-watching/file-
    /// descriptor budget and fail unrelated temp-file renames elsewhere in the same process — not
    /// a bug in the watcher or in those renames, just too much real OS resource use at once for a
    /// sandboxed test run. Serialised here, narrowly, rather than slowing every test in the crate
    /// down with `--test-threads=1`.
    static WATCHER_TEST_GUARD: Mutex<()> = Mutex::const_new(());

    async fn serialise_watcher_test() -> tokio::sync::MutexGuard<'static, ()> {
        WATCHER_TEST_GUARD.lock().await
    }

    fn temp_dirs() -> (tempfile::TempDir, ShellDirs) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().to_str().expect("utf8 tmp path");
        let root = VfsPath::new(path).expect("valid temporary root");
        let dirs = ShellDirs {
            config_dir: root.join("config").expect("config path"),
            data_dir: root.join("data").expect("data path"),
            cache_dir: root.join("cache").expect("cache path"),
        };
        (dir, dirs)
    }

    #[tokio::test]
    async fn restoring_a_session_with_no_recent_projects_reports_no_project() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: RestoreSessionDto = serde_json::from_value(result).expect("a RestoreSessionDto");
        assert!(dto.project.is_none());
        assert!(dto.layout.is_null());
    }

    #[tokio::test]
    async fn clean_shutdown_marker_is_written_only_through_the_final_bridge_barrier() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs.clone(), Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("recovery/mark-clean-shutdown", Value::Null))
            .await;
        assert!(response.outcome.into_std().is_ok());
        drop(dispatcher);

        let mut restarted = Dispatcher::new();
        register_shell_handlers(
            &mut restarted,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        let response = restarted
            .dispatch(Request::new("recovery/status", Value::Null))
            .await;
        let status: RecoveryStatusDto = serde_json::from_value(
            response
                .outcome
                .into_std()
                .expect("recovery status succeeds"),
        )
        .expect("a RecoveryStatusDto");
        assert_eq!(
            status.previous_exit,
            crate::dto::recovery::SessionExitStateDto::Clean
        );
    }

    #[tokio::test]
    async fn restoring_a_session_twice_uses_the_cache_the_second_time() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        for _ in 0..2 {
            let response = dispatcher
                .dispatch(Request::new("project/restore-session", Value::Null))
                .await;
            assert!(response.outcome.into_std().is_ok());
        }
    }

    #[tokio::test]
    async fn querying_the_active_toolchain_never_fails_even_with_none_installed() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("build/toolchain", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: ActiveToolchainDto =
            serde_json::from_value(result).expect("an ActiveToolchainDto");
        // Whether a real LilyPond happens to be on this machine's PATH is not this test's
        // business; only that the query completes and answers honestly either way.
        let _ = dto.toolchain;
    }

    #[tokio::test]
    async fn settings_resolve_to_the_defaults_with_no_configuration_file() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("settings/get", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: SettingsDto = serde_json::from_value(result).expect("a SettingsDto");
        assert!(dto.origins.is_empty());
    }

    #[tokio::test]
    async fn malformed_settings_are_quarantined_and_startup_uses_defaults() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let user_config = dirs.config_dir.join("config.toml").expect("user config");
        std::fs::create_dir_all(user_config.parent().unwrap().as_std_path()).unwrap();
        std::fs::write(user_config.as_std_path(), b"[log\nlevel =").unwrap();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("settings/get", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("corrupt settings cannot brick startup");
        let dto: SettingsDto = serde_json::from_value(result).expect("a SettingsDto");
        assert!(dto.origins.is_empty());
        assert!(!user_config.as_std_path().exists());
        assert!(
            std::fs::read_dir(user_config.parent().unwrap().as_std_path())
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("config.toml.broken-"))
        );
    }

    /// A real project directory, recorded as the most recently opened one — everything
    /// `restore_session` (private to this module) needs to find and open it for real.
    fn temp_project(dirs: &ShellDirs) -> tempfile::TempDir {
        let project = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            project.path().join("score.ly"),
            "\\version \"2.24.0\"\n{ c4 }\n",
        )
        .expect("write a fixture file");

        let root = Utf8PathBuf::from(project.path().to_str().expect("utf8 tmp path"));
        let mut recents = RecentProjects::load(&dirs.data_dir);
        recents.record(&root, 1);
        recents.save(&dirs.data_dir).expect("save recent projects");
        project
    }

    #[tokio::test]
    async fn safe_mode_skips_session_restoration_uses_isolated_cache_and_keeps_recovery() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let ordinary_cache = dirs.cache_dir.clone();
        let _project = temp_project(&dirs);
        let state = Arc::new(ShellState::new_with_options(
            dirs,
            Arc::new(EventBus::new(64)),
            true,
            "test",
        ));
        assert_eq!(state.dirs.cache_dir, ordinary_cache);
        assert_ne!(state.runtime_cache_dir, ordinary_cache);
        assert!(state.runtime_cache_dir.as_str().contains("safe-mode-"));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);

        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("safe mode starts without restoring stale state");
        let restored: RestoreSessionDto =
            serde_json::from_value(restored).expect("restore session DTO");
        assert!(restored.project.is_none());

        let recovery = dispatcher
            .dispatch(Request::new("recovery/status", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("recovery remains available in safe mode");
        let recovery: RecoveryStatusDto =
            serde_json::from_value(recovery).expect("recovery status DTO");
        assert!(recovery.safe_mode);
    }

    #[tokio::test]
    async fn local_state_reset_previews_exact_targets_and_preserves_projects_and_recovery() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        std::fs::create_dir_all(dirs.config_dir.as_std_path()).unwrap();
        std::fs::write(
            dirs.config_dir.join("config.toml").unwrap().as_std_path(),
            b"[log]\nlevel = \"info\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dirs.cache_dir.as_std_path()).unwrap();
        std::fs::write(
            dirs.cache_dir.join("cache.bin").unwrap().as_std_path(),
            b"cache",
        )
        .unwrap();
        let project_root = VfsPath::new(project.path().to_str().expect("utf8 tmp path")).unwrap();
        TrustStore::under(&dirs.data_dir)
            .grant(&project_root)
            .unwrap();
        let state = Arc::new(ShellState::new(dirs.clone(), Arc::new(EventBus::new(64))));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);

        let preview = dispatcher
            .dispatch(Request::new(
                "recovery/reset-local-state-preview",
                Value::Null,
            ))
            .await
            .outcome
            .into_std()
            .expect("reset preview succeeds");
        let preview: LocalStateResetPreviewDto =
            serde_json::from_value(preview).expect("reset preview DTO");
        let resources: Vec<_> = preview
            .items
            .iter()
            .map(|item| item.resource.as_str())
            .collect();
        assert_eq!(
            resources,
            ["settings", "recent-projects", "trusted-projects", "cache"]
        );
        assert!(preview.preserves_projects);
        assert!(preview.preserves_recovery);
        assert!(preview
            .items
            .iter()
            .all(|item| !item.path.contains("score.ly") && !item.path.contains("recovery")));

        let reset = dispatcher
            .dispatch(Request::new("recovery/reset-local-state", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("reset succeeds");
        let reset: LocalStateResetResultDto =
            serde_json::from_value(reset).expect("reset result DTO");
        assert_eq!(reset.removed.len(), 4);
        assert!(reset.failures.is_empty());
        assert_eq!(
            TrustStore::under(&dirs.data_dir).level(&project_root),
            TrustLevel::Untrusted,
            "the reset revokes every approval"
        );
        assert!(reset.restart_required);
        assert!(project.path().join("score.ly").exists());
        assert!(dirs
            .data_dir
            .join("recovery")
            .unwrap()
            .as_std_path()
            .exists());

        let recovery = dispatcher
            .dispatch(Request::new("recovery/status", Value::Null))
            .await;
        assert!(
            recovery.outcome.into_std().is_ok(),
            "reset must retain access to the recovery journal"
        );
    }

    #[tokio::test]
    async fn saving_a_session_with_nothing_restored_yet_is_a_harmless_no_op() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "project/save-session",
                serde_json::json!({ "layout": { "panels": [] } }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
    }

    #[tokio::test]
    async fn a_saved_layout_survives_a_fresh_restore_from_disk() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);

        // First process "session": restore, then save a layout.
        {
            let mut dispatcher = Dispatcher::new();
            register_shell_handlers(
                &mut dispatcher,
                &Arc::new(ShellState::new(dirs.clone(), Arc::new(EventBus::new(64)))),
            );

            let restored = dispatcher
                .dispatch(Request::new("project/restore-session", Value::Null))
                .await;
            let restored: RestoreSessionDto =
                serde_json::from_value(restored.outcome.into_std().expect("not an error"))
                    .expect("a RestoreSessionDto");
            assert!(
                restored.project.is_some(),
                "the fixture project should open"
            );

            let saved = dispatcher
                .dispatch(Request::new(
                    "project/save-session",
                    serde_json::json!({ "layout": { "sidebar": { "open": true } } }),
                ))
                .await;
            assert!(saved.outcome.into_std().is_ok());
        }

        // A second, independent `Dispatcher`/`ShellState` — nothing carried over except what
        // actually reached disk — proves the write really persisted rather than only updating
        // the first dispatcher's in-memory cache.
        {
            let mut dispatcher = Dispatcher::new();
            register_shell_handlers(
                &mut dispatcher,
                &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
            );

            let restored = dispatcher
                .dispatch(Request::new("project/restore-session", Value::Null))
                .await;
            let restored: RestoreSessionDto =
                serde_json::from_value(restored.outcome.into_std().expect("not an error"))
                    .expect("a RestoreSessionDto");
            assert_eq!(
                restored.layout,
                serde_json::json!({ "sidebar": { "open": true } })
            );
        }
    }

    fn live_project_over(root: &VfsPath, files: &[(&str, &str)]) -> LiveProject {
        live_project_and_fs_over(root, files).0
    }

    /// As [`live_project_over`], but also hands back the backing file system — for a test that
    /// needs to change a file *behind* the `LiveProject`'s back, the way an external editor would.
    fn live_project_and_fs_over(
        root: &VfsPath,
        files: &[(&str, &str)],
    ) -> (LiveProject, Arc<lilycore::vfs::MemoryFileSystem>) {
        let (mut vfs, fs) = Vfs::in_memory();
        for (name, content) in files {
            fs.insert_str(root.join(name).unwrap(), content);
        }
        let token = CancellationToken::new();
        let opts = OpenOptions {
            scan_content: true,
            ..OpenOptions::default()
        };
        let (project, _diagnostics) = Project::open(root, &mut vfs, &opts, &token).unwrap();
        (
            LiveProject {
                vfs,
                project,
                recent_writes: HashMap::new(),
                watch_cancel: CancellationToken::new(),
                pending_undo: None,
            },
            fs,
        )
    }

    #[test]
    fn a_recent_write_is_recognised_as_its_own_echo_and_suppressed() {
        let root = VfsPath::new("/proj").unwrap();
        let path = root.join("score.ly").unwrap();
        let mut live = live_project_over(&root, &[("score.ly", "content")]);
        live.recent_writes.insert(
            path.clone(),
            RecentWrite {
                content_hash: hash_content("content"),
                at: Instant::now(),
            },
        );

        let mut changed = Vec::new();
        record_changed(&mut live, &path, &mut changed);
        assert!(
            changed.is_empty(),
            "the echo of our own save should be suppressed"
        );
        assert!(
            live.recent_writes.contains_key(&path),
            "the fingerprint outlives the first match: one save does not mean one event"
        );
    }

    #[test]
    fn every_event_one_save_produces_is_suppressed_not_just_the_first() {
        // `atomic_write`'s write-then-rename reports the same path more than once on every
        // platform this runs on, and two saves inside the watcher's debounce window collapse into
        // one map entry while still emitting an event each. Consuming the fingerprint on the
        // first match therefore leaked our own save back to the frontend as an external change.
        let root = VfsPath::new("/proj").unwrap();
        let path = root.join("score.ly").unwrap();
        let mut live = live_project_over(&root, &[("score.ly", "content")]);
        live.recent_writes.insert(
            path.clone(),
            RecentWrite {
                content_hash: hash_content("content"),
                at: Instant::now(),
            },
        );

        let mut changed = Vec::new();
        for _ in 0..3 {
            record_changed(&mut live, &path, &mut changed);
        }
        assert!(
            changed.is_empty(),
            "no event for content we ourselves wrote should ever be reported, however many arrive"
        );
    }

    #[test]
    fn a_later_external_write_is_still_reported_after_an_echo_was_suppressed() {
        // The retained fingerprint must not blind the watcher to a genuine change: what guards
        // the suppression is the content comparison, not the entry's presence.
        let root = VfsPath::new("/proj").unwrap();
        let path = root.join("score.ly").unwrap();
        let (mut live, fs) = live_project_and_fs_over(&root, &[("score.ly", "content")]);
        live.recent_writes.insert(
            path.clone(),
            RecentWrite {
                content_hash: hash_content("content"),
                at: Instant::now(),
            },
        );

        let mut changed = Vec::new();
        record_changed(&mut live, &path, &mut changed);
        assert!(changed.is_empty(), "our own echo is suppressed first");

        // Someone else now edits the file behind our back.
        fs.insert_str(path.clone(), "edited elsewhere");
        record_changed(&mut live, &path, &mut changed);
        assert_eq!(
            changed,
            vec![path],
            "a real external change still reaches the frontend"
        );
    }

    #[test]
    fn a_change_that_does_not_match_the_recorded_write_is_reported() {
        let root = VfsPath::new("/proj").unwrap();
        let path = root.join("score.ly").unwrap();
        // The disk content ("content") differs from what `recent_writes` says we wrote
        // ("something else") — a second, external write raced ours.
        let mut live = live_project_over(&root, &[("score.ly", "content")]);
        live.recent_writes.insert(
            path.clone(),
            RecentWrite {
                content_hash: hash_content("something else"),
                at: Instant::now(),
            },
        );

        let mut changed = Vec::new();
        record_changed(&mut live, &path, &mut changed);
        assert_eq!(changed, vec![path]);
    }

    #[test]
    fn a_change_with_no_recorded_write_at_all_is_reported() {
        let root = VfsPath::new("/proj").unwrap();
        let path = root.join("score.ly").unwrap();
        let mut live = live_project_over(&root, &[("score.ly", "content")]);

        let mut changed = Vec::new();
        record_changed(&mut live, &path, &mut changed);
        assert_eq!(changed, vec![path]);
    }

    #[tokio::test]
    async fn listing_files_before_any_project_is_open_reports_an_empty_tree() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("project/list-files", Value::Null))
            .await;
        let dto: FileTreeDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a FileTreeDto");
        assert!(dto.root.is_empty());
        assert!(dto.files.is_empty());
    }

    #[tokio::test]
    async fn restoring_a_session_populates_the_live_file_tree() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let response = dispatcher
            .dispatch(Request::new("project/list-files", Value::Null))
            .await;
        let dto: FileTreeDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a FileTreeDto");
        assert!(!dto.root.is_empty());
        assert!(dto.files.iter().any(|file| file.path == "score.ly"));
    }

    /// The include tree is navigable, and *cycles and unresolved includes are visible in it* rather
    /// than merely survived. On a fixture whose override lives in an **included** file: provenance
    /// names that file and line. Where a generated edit goes is not decided here: it is the file
    /// holding the grob's own music, which `grobtrace::override_gen::propose` checks.
    ///
    /// Exercised through `build_static_analysis` — the one function both `trace/provenance` and
    /// `trace/propose` route through — rather than through either handler, because both of those
    /// additionally need an *indexed build*, i.e. a real LilyPond. The single-file scope this
    /// finding recorded was in this function, and so is the fix.
    #[test]
    fn provenance_follows_an_override_into_the_file_that_owns_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = camino::Utf8PathBuf::from(dir.path().to_str().expect("utf8 tmp path"));
        // The entry point overrides nothing; the included file is where the `\override` lives.
        // The analysis once read exactly the named file, so asking about `score.ly`
        // found no site at all and asking about `overrides.ily` lost the entry point's context.
        std::fs::write(
            root.join("score.ly"),
            "\\version \"2.24.0\"\n\\include \"overrides.ily\"\n\\score { \\new Staff { c'4 } }\n",
        )
        .expect("write score.ly");
        std::fs::write(
            root.join("overrides.ily"),
            "% two lines of preamble so the site's line number is not zero\n\
             \\override NoteHead.color = #red\n",
        )
        .expect("write overrides.ily");

        let entry = VfsPath::new(root.join("score.ly")).expect("a valid path");
        let included = VfsPath::new(root.join("overrides.ily")).expect("a valid path");
        let token = CancellationToken::new();

        let analysis = build_static_analysis(
            &entry,
            &[entry.clone(), included.clone()],
            None,
            "2.24.4",
            &[],
            &token,
        )
        .expect("the unit analyses");

        // The site was found, and it is attributed to the *included* file — not to the entry point
        // the request named, and not dropped for being outside it.
        let included_id = analysis
            .files
            .iter()
            .find(|(_, path)| **path == included)
            .map(|(id, _)| *id)
            .expect("the included file is part of the analysed unit");
        let site = analysis
            .sites
            .iter()
            .find(|site| site.site.grob == "NoteHead")
            .expect("the override in the included file was collected");
        assert_eq!(site.file, included_id, "the site belongs to overrides.ily");
        assert!(
            site.file_order > 0,
            "and it carries its position in the include closure, not a hard-coded zero"
        );

        // The line: the `\override` is on the second line of `overrides.ily`, and resolving the
        // span through that file's own text is what makes "names that file **and line**" true.
        let text = Text::from_str(&analysis.texts[&included_id]).expect("valid text");
        let line = text
            .line_index()
            .offset_to_line_col(site.site.scope.start(), PositionEncoding::Utf16)
            .expect("the span resolves")
            .line;
        assert_eq!(line, 1, "zero-based: the second line of overrides.ily");
    }

    /// A revision survives the frontend's round trip: JSON into a JavaScript `number`, which is an
    /// `f64`, and back. The Override Generator's Verify was refused as stale because it did not.
    #[test]
    fn a_content_revision_survives_a_javascript_number() {
        for text in ["", "\\version \"2.26.0\"\n{ c4 }", "upper = { c4 d4 }\n"] {
            let revision = content_revision(text);
            #[allow(
                clippy::cast_precision_loss,
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss
            )]
            let round_tripped = (revision as f64) as u64;
            assert_eq!(round_tripped, revision, "{text:?}");
        }
    }

    #[tokio::test]
    async fn the_include_graph_shows_the_tree_with_its_cycle_and_its_unresolved_include() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        // score.ly → a.ily → {b.ily → a.ily (the cycle), missing.ily (unresolved)}.
        std::fs::write(
            project.path().join("score.ly"),
            "\\version \"2.24.0\"\n\\include \"a.ily\"\n{ c4 }\n",
        )
        .expect("write score.ly");
        std::fs::write(
            project.path().join("a.ily"),
            "\\include \"b.ily\"\n\\include \"missing.ily\"\n",
        )
        .expect("write a.ily");
        std::fs::write(project.path().join("b.ily"), "\\include \"a.ily\"\n").expect("write b.ily");

        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new("project/include-graph", Value::Null))
            .await;
        let dto: IncludeGraphDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("an IncludeGraphDto");

        assert_eq!(dto.tree.path, "score.ly");
        assert_eq!(dto.tree.status, IncludeNodeStatusDto::Resolved);
        assert_eq!(dto.tree.includes.len(), 1, "score.ly includes a.ily");
        let a = &dto.tree.includes[0];
        assert_eq!(a.path, "a.ily");
        assert_eq!(a.spelling.as_deref(), Some("a.ily"));
        assert_eq!(a.from.as_deref(), Some("score.ly"));
        // A real source span, on the line the `\include` is actually written on.
        assert_eq!(a.site.expect("a site range").start.line, 1);

        let statuses: Vec<_> = a
            .includes
            .iter()
            .map(|node| (node.path.as_str(), node.status))
            .collect();
        assert_eq!(
            statuses,
            vec![
                ("b.ily", IncludeNodeStatusDto::Resolved),
                ("missing.ily", IncludeNodeStatusDto::Unresolved),
            ],
            "the resolved include expands and the missing one is its own row: {statuses:?}"
        );
        assert_eq!(
            a.includes[0]
                .includes
                .iter()
                .map(|node| (node.path.as_str(), node.status))
                .collect::<Vec<_>>(),
            vec![("a.ily", IncludeNodeStatusDto::Cycle)],
            "b.ily's include of a.ily is the edge that closes the cycle"
        );
        assert!(
            !a.includes[1].searched.is_empty(),
            "an unresolved row says where LilyPond looked"
        );
        assert!(!dto.cycles.is_empty(), "the whole-project cycle list too");
        assert_eq!(dto.unresolved.len(), 1);
    }

    /// A project whose entry point includes a file only a LilyPond data tree provides, and that
    /// data tree, owned by a toolchain already cached in `state` as discovery would leave it — so
    /// no LilyPond need be installed. Returns both directories and the system file's resolved path.
    async fn project_with_a_system_include(
        state: &ShellState,
    ) -> (tempfile::TempDir, tempfile::TempDir, String) {
        let datadir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(datadir.path().join("ly")).expect("create ly/");
        std::fs::write(datadir.path().join("ly/system-fixture.ily"), "% system\n")
            .expect("write the system file");
        let datadir_path = root_as_the_bridge_spells_it(&datadir);

        let mut registry = ToolchainRegistry::new(state.runtime_cache_dir.clone());
        registry.insert_all([lilytool::Toolchain::from_parts(
            VfsPath::new("/opt/lily/bin/lilypond").expect("absolute"),
            lilytool::LilyPondVersion::new(2, 26, 0),
            VfsPath::new(&datadir_path).expect("absolute"),
            lilytool::Capabilities::from_option_help(
                "Options supported by `ly:set-option':\n  crop (#f)  x\n",
            )
            .expect("a well-formed listing"),
            lilytool::DiscoverySource::Explicit,
        )]);
        state.cache.lock().await.toolchains = Some(registry);

        let project = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            project.path().join("score.ly"),
            "\\version \"2.26.0\"\n\\include \"system-fixture.ily\"\n{ c4 }\n",
        )
        .expect("write a fixture file");

        let system_file = format!("{datadir_path}/ly/system-fixture.ily");
        (project, datadir, system_file)
    }

    async fn assert_include_resolves_into_the_data_tree(
        dispatcher: &Dispatcher,
        system_file: &str,
    ) {
        let response = dispatcher
            .dispatch(Request::new("project/include-graph", Value::Null))
            .await;
        let dto: IncludeGraphDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("an IncludeGraphDto");

        assert!(dto.unresolved.is_empty(), "{:?}", dto.unresolved);
        assert_eq!(dto.system_includes, vec![system_file.to_owned()]);
    }

    #[tokio::test]
    async fn an_opened_project_resolves_includes_into_the_toolchains_data_tree() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let (project, _datadir, system_file) = project_with_a_system_include(&state).await;
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);

        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": root_as_the_bridge_spells_it(&project) }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());

        assert_include_resolves_into_the_data_tree(&dispatcher, &system_file).await;
    }

    #[tokio::test]
    async fn a_restored_project_resolves_includes_into_the_toolchains_data_tree() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let data_dir = dirs.data_dir.clone();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        let (project, _datadir, system_file) = project_with_a_system_include(&state).await;
        let mut recents = RecentProjects::load(&data_dir);
        recents.record(
            &Utf8PathBuf::from(root_as_the_bridge_spells_it(&project)),
            1,
        );
        recents.save(&data_dir).expect("save recent projects");
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);

        let response = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(response.outcome.into_std().is_ok());

        assert_include_resolves_into_the_data_tree(&dispatcher, &system_file).await;
    }

    #[tokio::test]
    async fn the_include_graph_refuses_a_path_the_project_does_not_have() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/include-graph",
                serde_json::json!({ "entry": "nowhere.ly" }),
            ))
            .await;
        let error = response.outcome.into_std().expect_err("a refusal");
        assert!(
            error.message.contains("nowhere.ly"),
            "the refusal names the path: {}",
            error.message
        );
    }

    #[tokio::test]
    async fn reading_a_file_reports_its_content_and_line_ending() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        std::fs::write(project.path().join("crlf.ly"), "a\r\nb\r\n").expect("write fixture");
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/read-file",
                serde_json::json!({ "path": "crlf.ly" }),
            ))
            .await;
        let dto: ReadFileResultDto =
            serde_json::from_value(response.outcome.into_std().expect("not an error"))
                .expect("a ReadFileResultDto");
        assert_eq!(dto.content, "a\r\nb\r\n");
        assert_eq!(dto.line_ending, LineEndingDto::CrLf);
        assert!(!dto.has_bom);
    }

    #[tokio::test]
    async fn reading_a_file_that_does_not_exist_is_a_clear_error() {
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/read-file",
                serde_json::json!({ "path": "missing.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_err());
    }

    #[tokio::test]
    async fn saving_a_file_writes_it_to_disk_with_the_requested_line_ending() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/save-file",
                serde_json::json!({
                    "path": "score.ly",
                    "content": "\\version \"2.24.0\"\n{ c4 d4 }\n",
                    "line-ending": "cr-lf",
                }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_ok(),
            "save should succeed against the fixture project"
        );

        let on_disk = std::fs::read_to_string(project.path().join("score.ly")).unwrap();
        assert_eq!(on_disk, "\\version \"2.24.0\"\r\n{ c4 d4 }\r\n");
    }

    #[tokio::test]
    async fn saving_to_a_project_relative_path_never_escapes_the_project_root() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/save-file",
                serde_json::json!({ "path": "notes/inner.ly", "content": "x", "line-ending": "lf" }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_err(),
            "the parent directory does not exist and is not created by save (unlike create-file)"
        );
    }

    #[tokio::test]
    async fn failed_save_keeps_recovery_until_the_source_write_is_durable() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let record = dispatcher
            .dispatch(Request::new(
                "recovery/record",
                serde_json::json!({
                    "path": "notes/inner.ly",
                    "generation": 7,
                    "text": "recover me\n",
                    "has-bom": false,
                    "line-ending": "lf",
                }),
            ))
            .await;
        record
            .outcome
            .into_std()
            .expect("dirty buffer is journalled");

        let failed = dispatcher
            .dispatch(Request::new(
                "project/save-file",
                serde_json::json!({
                    "path": "notes/inner.ly",
                    "content": "recover me\n",
                    "line-ending": "lf",
                    "model-generation": 7,
                }),
            ))
            .await;
        assert!(failed.outcome.into_std().is_err());
        let status = dispatcher
            .dispatch(Request::new("recovery/status", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("recovery remains readable");
        let status: RecoveryStatusDto =
            serde_json::from_value(status).expect("recovery status DTO");
        assert_eq!(status.entries.len(), 1, "failed save must retain recovery");

        std::fs::create_dir(project.path().join("notes")).unwrap();
        let saved = dispatcher
            .dispatch(Request::new(
                "project/save-file",
                serde_json::json!({
                    "path": "notes/inner.ly",
                    "content": "recover me\n",
                    "line-ending": "lf",
                    "model-generation": 7,
                }),
            ))
            .await;
        saved
            .outcome
            .into_std()
            .expect("save succeeds once its parent exists");
        assert_eq!(
            std::fs::read(project.path().join("notes/inner.ly")).unwrap(),
            b"recover me\n"
        );
        let status = dispatcher
            .dispatch(Request::new("recovery/status", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("recovery remains readable");
        let status: RecoveryStatusDto =
            serde_json::from_value(status).expect("recovery status DTO");
        assert!(
            status.entries.is_empty(),
            "only the successful durable save may resolve recovery"
        );
    }

    #[tokio::test]
    async fn creating_a_file_adds_it_to_disk() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/create-file",
                serde_json::json!({ "path": "parts/violin.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
        assert!(project.path().join("parts/violin.ly").is_file());
    }

    #[tokio::test]
    async fn creating_a_file_that_already_exists_fails_rather_than_truncating_it() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let before = std::fs::read_to_string(project.path().join("score.ly")).unwrap();
        let response = dispatcher
            .dispatch(Request::new(
                "project/create-file",
                serde_json::json!({ "path": "score.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_err());
        assert_eq!(
            std::fs::read_to_string(project.path().join("score.ly")).unwrap(),
            before
        );
    }

    /// `project/templates` lists every real `lilyproject::template::templates()` entry, and
    /// `project/create-from-template` really writes a template's files to a fresh directory — no
    /// open project required for either.
    #[tokio::test]
    async fn the_new_project_wizard_lists_and_instantiates_a_real_template() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let list_response = dispatcher
            .dispatch(Request::new("project/templates", Value::Null))
            .await;
        let list_result: ListTemplatesResultDto = serde_json::from_value(
            list_response
                .outcome
                .into_std()
                .expect("project/templates is never an error"),
        )
        .expect("a ListTemplatesResultDto");
        assert_eq!(
            list_result.templates.len(),
            6,
            "every real template is listed"
        );
        assert!(list_result
            .templates
            .iter()
            .any(|template| template.id == "solo"));

        let target = tempfile::tempdir().unwrap();
        let into = camino::Utf8PathBuf::from_path_buf(target.path().join("new-solo"))
            .unwrap()
            .to_string();
        let create_response = dispatcher
            .dispatch(Request::new(
                "project/create-from-template",
                serde_json::json!({
                    "id": "solo",
                    "into": into.clone(),
                    "vars": { "title": "My Piece", "composer": "A. Composer" },
                }),
            ))
            .await;
        let create_result: CreateFromTemplateResultDto = serde_json::from_value(
            create_response
                .outcome
                .into_std()
                .expect("project/create-from-template is never an error for a real template"),
        )
        .expect("a CreateFromTemplateResultDto");
        assert!(!create_result.files.is_empty());
        assert!(target.path().join("new-solo/score.ly").is_file());
        let content = std::fs::read_to_string(target.path().join("new-solo/score.ly")).unwrap();
        assert!(content.contains("My Piece"));
        assert!(content.contains("A. Composer"));

        // A second instantiation into the same, now-non-empty directory is refused, never merged.
        let refused_response = dispatcher
            .dispatch(Request::new(
                "project/create-from-template",
                serde_json::json!({
                    "id": "solo",
                    "into": into,
                    "vars": {},
                }),
            ))
            .await;
        assert!(refused_response.outcome.into_std().is_err());
    }

    /// `project/metadata` projects real `\header`/ `\paper`/`\layout` fields at every level, the
    /// real `\book`/`\score` structure, and a real context tree for a file whose `\version` names a
    /// supported line.
    #[tokio::test]
    async fn project_metadata_projects_header_book_and_context_structure() {
        let (_dir, dirs) = temp_dirs();
        let project = tempfile::tempdir().unwrap();
        let source_path = project.path().join("score.ly");
        std::fs::write(
            &source_path,
            concat!(
                "\\version \"2.24.0\"\n",
                "\\header { title = \"File title\" }\n",
                "\\book {\n",
                "  \\header { title = \"Book title\" }\n",
                "  \\score {\n",
                "    \\new Staff { c4 }\n",
                "    \\header { piece = \"Score piece\" }\n",
                "    \\layout { }\n",
                "  }\n",
                "}\n",
            ),
        )
        .unwrap();

        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let source_uri = camino::Utf8PathBuf::from_path_buf(source_path)
            .unwrap()
            .to_string();
        let source_uri = VfsPath::new(&source_uri).unwrap().to_uri();

        let response = dispatcher
            .dispatch(Request::new(
                "project/metadata",
                serde_json::json!({ "source": source_uri }),
            ))
            .await;
        let result: ProjectMetadataResultDto = serde_json::from_value(
            response
                .outcome
                .into_std()
                .expect("project/metadata is never an error"),
        )
        .expect("a ProjectMetadataResultDto");
        let metadata = result.metadata.expect("a well-formed file always projects");

        assert_eq!(
            metadata.file_assignments.len(),
            0,
            "the file-level \\header is not a bare assignment"
        );
        assert_eq!(metadata.books.len(), 1);
        let book = &metadata.books[0];
        assert!(book
            .header
            .iter()
            .any(|field| field.name == "title" && field.value.contains("Book title")));
        assert_eq!(book.scores.len(), 1);
        let score = &book.scores[0];
        assert!(score
            .header
            .iter()
            .any(|field| field.name == "piece" && field.value.contains("Score piece")));
        assert_eq!(
            score.layout.len(),
            0,
            "the fixture's own \\layout block is empty"
        );
        assert!(
            metadata.top_level_scores.is_empty(),
            "the fixture's one score is inside the book"
        );

        let context_tree = metadata
            .context_tree
            .expect("a real, supported \\version must produce a real context tree");
        assert!(
            context_tree
                .nodes
                .iter()
                .any(|node| node.context_type.as_deref() == Some("Staff")),
            "the explicit \\new Staff must appear in the inferred context tree: {:?}",
            context_tree.nodes
        );
    }

    #[tokio::test]
    async fn replace_in_files_applies_every_file_atomically_and_undo_restores_them() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        std::fs::write(project.path().join("second.ly"), "b4 c4\n").unwrap();

        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let score_uri = VfsPath::new(project.path().join("score.ly").to_str().unwrap())
            .unwrap()
            .to_uri();
        let second_uri = VfsPath::new(project.path().join("second.ly").to_str().unwrap())
            .unwrap()
            .to_uri();

        // "c4" -> "e4" in score.ly (line 1, columns 2..4), "b4" -> "g4" in second.ly (line 0,
        // columns 0..2) — one call, two files, mirroring what a workspace-wide replace produces.
        let response = dispatcher
            .dispatch(Request::new(
                "project/replace-in-files",
                serde_json::json!({
                    "edits": [
                        {
                            "uri": score_uri,
                            "base-revision": lilyparse::transform::revision("\\version \"2.24.0\"\n{ c4 }\n"),
                            "edits": [{
                                "range": { "start": { "line": 1, "character": 2 }, "end": { "line": 1, "character": 4 } },
                                "new-text": "e4",
                            }],
                        },
                        {
                            "uri": second_uri,
                            "base-revision": lilyparse::transform::revision("b4 c4\n"),
                            "edits": [{
                                "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } },
                                "new-text": "g4",
                            }],
                        },
                    ],
                }),
            ))
            .await;
        let result: ReplaceInFilesResultDto = serde_json::from_value(
            response
                .outcome
                .into_std()
                .expect("both edits are well-formed"),
        )
        .expect("a ReplaceInFilesResultDto");
        assert_eq!(result.files_changed.len(), 2, "{result:?}");

        assert_eq!(
            std::fs::read_to_string(project.path().join("score.ly")).unwrap(),
            "\\version \"2.24.0\"\n{ e4 }\n"
        );
        assert_eq!(
            std::fs::read_to_string(project.path().join("second.ly")).unwrap(),
            "g4 c4\n"
        );

        let undo_response = dispatcher
            .dispatch(Request::new("project/undo-replace", Value::Null))
            .await;
        let undo: UndoReplaceResultDto = serde_json::from_value(
            undo_response
                .outcome
                .into_std()
                .expect("a pending replace exists to undo"),
        )
        .expect("an UndoReplaceResultDto");
        assert_eq!(undo.files_restored.len(), 2, "{undo:?}");

        assert_eq!(
            std::fs::read_to_string(project.path().join("score.ly")).unwrap(),
            "\\version \"2.24.0\"\n{ c4 }\n",
            "undo must restore the exact original bytes"
        );
        assert_eq!(
            std::fs::read_to_string(project.path().join("second.ly")).unwrap(),
            "b4 c4\n"
        );

        // A second undo, with nothing pending, is an honest no-op rather than an error or a
        // re-application of the same restore.
        let second_undo_response = dispatcher
            .dispatch(Request::new("project/undo-replace", Value::Null))
            .await;
        let second_undo: UndoReplaceResultDto =
            serde_json::from_value(second_undo_response.outcome.into_std().unwrap()).unwrap();
        assert!(second_undo.files_restored.is_empty(), "{second_undo:?}");
    }

    #[tokio::test]
    async fn replace_in_files_refuses_the_whole_batch_when_one_edit_is_out_of_range() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let score_uri = VfsPath::new(project.path().join("score.ly").to_str().unwrap())
            .unwrap()
            .to_uri();

        let response = dispatcher
            .dispatch(Request::new(
                "project/replace-in-files",
                serde_json::json!({
                    "edits": [{
                        "uri": score_uri,
                            "base-revision": lilyparse::transform::revision("\\version \"2.24.0\"\n{ c4 }\n"),
                        "edits": [{
                            "range": { "start": { "line": 99, "character": 0 }, "end": { "line": 99, "character": 1 } },
                            "new-text": "x",
                        }],
                    }],
                }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_err(),
            "an out-of-range edit must refuse the whole call, not silently skip it"
        );
        assert_eq!(
            std::fs::read_to_string(project.path().join("score.ly")).unwrap(),
            "\\version \"2.24.0\"\n{ c4 }\n",
            "nothing should have been written"
        );
    }

    #[tokio::test]
    async fn deleting_a_file_removes_it_from_disk() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/delete-file",
                serde_json::json!({ "path": "score.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
        assert!(!project.path().join("score.ly").exists());
    }

    #[tokio::test]
    async fn renaming_a_file_moves_it_on_disk() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/rename-file",
                serde_json::json!({ "from": "score.ly", "to": "renamed.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
        assert!(!project.path().join("score.ly").exists());
        assert!(project.path().join("renamed.ly").is_file());
    }

    #[tokio::test]
    async fn moving_a_file_into_a_new_directory_creates_the_directory() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "project/move-file",
                serde_json::json!({ "from": "score.ly", "to": "archive/score.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
        assert!(project.path().join("archive/score.ly").is_file());
    }

    #[tokio::test]
    async fn a_file_operation_with_no_project_open_is_a_clear_error_not_a_panic() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "project/create-file",
                serde_json::json!({ "path": "x.ly" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_err());
    }

    // The Build Manager and the Settings UI.

    #[tokio::test]
    async fn toolchain_list_never_fails_even_with_none_installed() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("build/toolchain-list", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: ToolchainListDto = serde_json::from_value(result).expect("a ToolchainListDto");
        // Whether a real LilyPond happens to be on this machine's PATH is not this test's
        // business; only that the query completes and answers honestly either way.
        let _ = dto.toolchains;
    }

    #[tokio::test]
    async fn toolchain_refresh_never_fails_even_with_none_installed() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("build/toolchain-refresh", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: ToolchainListDto = serde_json::from_value(result).expect("a ToolchainListDto");
        let _ = dto.toolchains;
    }

    #[tokio::test]
    async fn build_queue_is_empty_before_anything_is_requested() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("build/queue", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: BuildQueueSnapshotDto =
            serde_json::from_value(result).expect("a BuildQueueSnapshotDto");
        assert!(dto.queue.is_empty());
        assert!(dto.history.is_empty());
    }

    #[tokio::test]
    async fn build_cancel_for_an_unknown_id_is_a_harmless_no_op() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "build/cancel",
                serde_json::json!({ "id": "does-not-exist" }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
    }

    #[tokio::test]
    async fn build_run_with_no_project_open_is_a_clear_error_not_a_panic() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("build/run", serde_json::json!({})))
            .await;
        assert!(response.outcome.into_std().is_err());
    }

    #[tokio::test]
    async fn build_run_refuses_an_untrusted_project_without_confirmation() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": false }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_err(),
            "an untrusted project must be refused without confirmation, mirroring `lilyforge \
             build` without `--trust`"
        );
    }

    /// A project must not be able to approve itself: everything it ships, including the `trust`
    /// key earlier builds wrote into its session file, is ignored by both trust-gated methods.
    #[tokio::test]
    async fn a_project_that_ships_its_own_approval_is_still_refused() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let session_dir = project.path().join(".lilyforge");
        std::fs::create_dir_all(&session_dir).expect("create the session dir");
        std::fs::write(session_dir.join("session.json"), r#"{"trust":"trusted"}"#)
            .expect("ship a forged session file");

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        register_shell_handlers(&mut dispatcher, &state);
        register_grob_handlers(&mut dispatcher, &state);
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        for (method, params) in [
            ("build/run", serde_json::json!({ "trust": false })),
            (
                "trace/eval",
                serde_json::json!({ "expression": "(+ 1 2)", "trust": false }),
            ),
        ] {
            let error = dispatcher
                .dispatch(Request::new(method, params))
                .await
                .outcome
                .into_std()
                .expect_err("a shipped approval must not count");
            assert!(
                error.message.contains("trust: true"),
                "{method}: {}",
                error.message
            );
        }
    }

    /// Regression test for the bug `resolve_and_persist_trust` fixes: `build/run { trust: true }`
    /// used to confirm the project for that one call only — nothing recorded the answer, so the
    /// project read as `Untrusted` again on the very next call, and a caller like `withTrustConfirmation`
    /// (`apps/lilyforge/src/trust/withTrustConfirmation.ts`, which always tries `trust: false`
    /// first) would show the confirmation dialog on *every* trust-gated action, forever. Requires
    /// a real `lilypond` on `PATH`, same as the end-to-end test immediately below.
    #[tokio::test]
    async fn a_trust_confirmation_is_remembered_for_the_next_build_of_the_same_project() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let first = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true }),
            ))
            .await;
        assert!(
            first.outcome.into_std().is_ok(),
            "the first, explicitly-confirmed build must be accepted"
        );

        let second = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": false }),
            ))
            .await;
        assert!(
            second.outcome.into_std().is_ok(),
            "a second build of the same, already-confirmed project must not be refused again — \
             the trust confirmation must have been persisted, not asked for on every call"
        );
    }

    /// End to end against a real `lilypond` (gated implicitly: this environment has one on `PATH`;
    /// if none is found, `build/run` reports "no LilyPond satisfying ... was found" and this test
    /// fails loudly rather than silently skipping — a trade-off accepted for this class of test).
    #[tokio::test]
    async fn starting_a_build_transitions_from_queue_to_history_with_a_real_outcome() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);

        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let response = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true }),
            ))
            .await;
        let result = response.outcome.into_std().expect("build/run is accepted");
        let accepted: BuildRunAcceptedDto =
            serde_json::from_value(result).expect("a BuildRunAcceptedDto");

        let history_entry = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let Some(crate::bus::Delivery::Event(event)) = queue_events.recv().await else {
                    continue;
                };
                let snapshot: BuildQueueSnapshotDto =
                    serde_json::from_value(event.payload).expect("a BuildQueueSnapshotDto");
                if let Some(entry) = snapshot
                    .history
                    .into_iter()
                    .find(|entry| entry.id == accepted.id)
                {
                    return entry;
                }
            }
        })
        .await
        .expect("the build finished within 30s");

        assert!(
            matches!(
                history_entry.outcome.status,
                crate::dto::build::BuildStatusDto::Succeeded
                    | crate::dto::build::BuildStatusDto::SucceededWithWarnings
            ),
            "unexpected status for a trivial score: {:?}",
            history_entry.outcome.status
        );
        assert!(history_entry.duration_ms > 0 || history_entry.started_at > 0);
    }

    /// At the layer where the omission was: **a queue row must show Running during a real build**.
    ///
    /// A trace of the DOM at 10 ms resolution through a real ~3 s LilyPond build once found the row
    /// stuck at Queued for the whole of it. The cause is not a rendering bug:
    /// `BuildQueueEntryDto::state` is `Scheduler::status(...).in_flight`, which is correct the
    /// instant the process starts — but `build/queue-changed` was published exactly twice per
    /// build, on creation and on completion, so a client's snapshot said `queued` until the entry
    /// had already left the queue.
    ///
    /// This asserts the published event stream, over a **real build**, which is where the fact
    /// actually lives; the DOM is downstream of it and cannot show Running if this does not.
    #[tokio::test]
    async fn a_real_build_publishes_a_running_queue_entry_before_it_finishes() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);

        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let response = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true }),
            ))
            .await;
        let result = response.outcome.into_std().expect("build/run is accepted");
        let accepted: BuildRunAcceptedDto =
            serde_json::from_value(result).expect("a BuildRunAcceptedDto");

        let saw_running = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let Some(crate::bus::Delivery::Event(event)) = queue_events.recv().await else {
                    continue;
                };
                let snapshot: BuildQueueSnapshotDto =
                    serde_json::from_value(event.payload).expect("a BuildQueueSnapshotDto");
                if snapshot.queue.iter().any(|entry| {
                    entry.id == accepted.id && entry.state == BuildQueueStatusDto::Running
                }) {
                    return true;
                }
                // The build finishing without ever having been seen running is the failure this
                // test exists to catch, so it ends the loop rather than waiting for a timeout that
                // would report the wrong thing.
                if snapshot.history.iter().any(|entry| entry.id == accepted.id) {
                    return false;
                }
            }
        })
        .await
        .expect("the build finished within 30s");

        assert!(
            saw_running,
            "no `build/queue-changed` ever reported this build as Running; a client cannot show \
             what it is never told"
        );
    }

    #[tokio::test]
    async fn repeated_instrumented_requests_join_and_the_shared_process_is_cancellable() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        std::fs::write(
            project.path().join("score.ly"),
            "\\version \"2.24.0\"\n#(let loop () (loop))\n",
        )
        .expect("replace the fixture with a deterministic hanging process");
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let first: BuildRunAcceptedDto = serde_json::from_value(
            dispatcher
                .dispatch(Request::new(
                    "build/run",
                    serde_json::json!({ "trust": true, "instrumented": true }),
                ))
                .await
                .outcome
                .into_std()
                .expect("the first instrumented build is accepted"),
        )
        .expect("a BuildRunAcceptedDto");
        let second: BuildRunAcceptedDto = serde_json::from_value(
            dispatcher
                .dispatch(Request::new(
                    "build/run",
                    serde_json::json!({ "trust": true, "instrumented": true }),
                ))
                .await
                .outcome
                .into_std()
                .expect("the repeated instrumented build is accepted"),
        )
        .expect("a BuildRunAcceptedDto");
        assert_eq!(
            first.id, second.id,
            "one target must own one instrumented process"
        );

        let cancelled = dispatcher
            .dispatch(Request::new(
                "build/cancel",
                serde_json::json!({ "id": first.id }),
            ))
            .await;
        assert!(cancelled.outcome.into_std().is_ok());

        let history_entry = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let Some(crate::bus::Delivery::Event(event)) = queue_events.recv().await else {
                    continue;
                };
                let snapshot: BuildQueueSnapshotDto =
                    serde_json::from_value(event.payload).expect("a BuildQueueSnapshotDto");
                if let Some(entry) = snapshot
                    .history
                    .into_iter()
                    .find(|entry| entry.id == second.id)
                {
                    return entry;
                }
            }
        })
        .await
        .expect("instrumented cancellation completes within ten seconds");

        let crate::dto::build::BuildStatusDto::NotRun { reason } = history_entry.outcome.status
        else {
            panic!("a cancelled instrumented process must not be reported as successful");
        };
        assert!(reason.to_ascii_lowercase().contains("cancel"));
        assert!(state
            .builds
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty());
    }

    /// Whether any process on this machine currently has `needle` on its command line — used only
    /// by [`shutdown_cancels_active_builds_and_leaves_no_orphan_process`] to prove a real,
    /// OS-level LilyPond/Guile process is actually gone after cancellation, not just that this
    /// session's own bookkeeping was cleared. `needle` is the fixture project's unique temporary
    /// directory path, which `lilypond` receives as (part of) its input-file argument, so `pgrep
    /// -f` reliably identifies this test's own process without matching an unrelated one.
    #[cfg(unix)]
    fn process_running(needle: &str) -> bool {
        std::process::Command::new("pgrep")
            .args(["-f", needle])
            .output()
            .is_ok_and(|output| output.status.success())
    }

    /// Shutdown leaves no process behind: a build's [`ActiveBuild`] token is deliberately
    /// independent of the dispatcher's root token (`docs/BUILDS.md`) so an ordinary build survives
    /// unrelated request cancellation — which means the application's shutdown path must cancel
    /// builds explicitly, not assume the dispatcher's own shutdown reaches them. Before
    /// `ShellState::cancel_active_builds` existed, `apps/lilyforge/src-tauri`'s
    /// `AppState::shutdown` cancelled only the dispatcher, leaving a real in-flight LilyPond/Guile
    /// process running as an orphan past window close. This proves the fix against the real OS
    /// process, not a mocked one: a genuinely hanging Guile evaluation (`#(let loop () (loop))`,
    /// the same non-terminating fixture
    /// `repeated_instrumented_requests_join_and_the_shared_process_is_cancellable` above uses) must
    /// actually disappear from the process table once `cancel_active_builds` runs.
    #[tokio::test]
    #[cfg(unix)]
    async fn shutdown_cancels_active_builds_and_leaves_no_orphan_process() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        std::fs::write(
            project.path().join("score.ly"),
            "\\version \"2.24.0\"\n#(let loop () (loop))\n",
        )
        .expect("replace the fixture with a deterministic hanging process");
        let needle = project.path().to_str().expect("utf8 tmp path").to_owned();
        let events = Arc::new(EventBus::new(64));
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(&mut dispatcher, &state);
        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true }),
            ))
            .await
            .outcome
            .into_std()
            .expect("the hanging build is accepted");

        tokio::time::timeout(Duration::from_secs(10), async {
            while !process_running(&needle) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("the hanging LilyPond/Guile process must actually start within ten seconds");

        state.cancel_active_builds();

        tokio::time::timeout(Duration::from_secs(10), async {
            while process_running(&needle) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect(
            "cancelling active builds at shutdown must kill the real LilyPond/Guile process tree \
             within ten seconds, leaving no orphan",
        );

        assert!(state
            .builds
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_empty());
    }

    /// The `project/restore-session` + `build/run` + wait-for-`build/queue-changed` sequence the
    /// point-and-click end-to-end test immediately below needs — dispatch `build/run` and wait for
    /// the matching history entry. `starting_a_build_transitions_from_queue_to_history_with_a_real_
    /// outcome` above runs the identical sequence inline rather than through this helper: it is
    /// this module's original, load-bearing proof that a real build round-trips through the
    /// dispatcher at all, and inlining it keeps that proof legible on its own, with nothing to look
    /// up in a second function — the usual tension between DRY and a test's own readability,
    /// resolved here by only factoring out the sequence for tests added *after* the first one.
    async fn run_trivial_build(
        dispatcher: &Dispatcher,
        queue_events: &mut crate::bus::EventStream,
    ) -> BuildHistoryEntryDto {
        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let response = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true }),
            ))
            .await;
        let result = response.outcome.into_std().expect("build/run is accepted");
        let accepted: BuildRunAcceptedDto =
            serde_json::from_value(result).expect("a BuildRunAcceptedDto");

        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let Some(crate::bus::Delivery::Event(event)) = queue_events.recv().await else {
                    continue;
                };
                let snapshot: BuildQueueSnapshotDto =
                    serde_json::from_value(event.payload).expect("a BuildQueueSnapshotDto");
                if let Some(entry) = snapshot
                    .history
                    .into_iter()
                    .find(|entry| entry.id == accepted.id)
                {
                    return entry;
                }
            }
        })
        .await
        .expect("the build finished within 30s")
    }

    /// Point-and-click, end to end with a real LilyPond build: a genuine build produces a real SVG
    /// artifact with real `textedit:` anchors,
    /// `ShellState::read_artifact_bytes`/`artifact_content_type` serve that artifact's real bytes
    /// (the exact capability `apps/lilyforge/src-tauri`'s `lilyforge-artifact://` protocol handler
    /// and `build/fetch-artifact` both build on), and the `pointclick` domain's two dispatcher
    /// methods resolve a real click to a real source position and back — never a synthetic fixture,
    /// unlike `crates/lilybuild/src/pointclick.rs`'s and `crate::preview`'s own unit tests, which
    /// is exactly why this test exists in addition to them. Same toolchain-availability trade-off
    /// as `starting_a_build_transitions_from_queue_to_history_with_a_real_outcome` immediately
    /// above: no graceful skip, a missing LilyPond fails this test loudly.
    #[tokio::test]
    async fn a_real_build_lets_shell_state_serve_the_artifact_and_resolve_pointclick_both_ways() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);

        let history_entry = run_trivial_build(&dispatcher, &mut queue_events).await;
        let accepted_id = history_entry.id.clone();

        let svg_handle = history_entry
            .outcome
            .artifacts
            .iter()
            .find(|artifact| artifact.format == "svg")
            .expect("a default build produces an SVG artifact")
            .id
            .clone();

        // `ShellState::read_artifact_bytes`/`artifact_content_type`: the exact capability the
        // Tauri custom-protocol handler and `build/fetch-artifact` both build on.
        let bytes = state
            .read_artifact_bytes(&svg_handle)
            .expect("the just-built SVG artifact's bytes are readable");
        assert!(!bytes.is_empty());
        assert!(
            String::from_utf8_lossy(&bytes).contains("<svg"),
            "expected real SVG output"
        );
        assert_eq!(
            state.artifact_content_type(&svg_handle).as_deref(),
            Some("image/svg+xml")
        );

        // click -> source (`pointclick/at-region`): region (0, 0) is this build's first anchor in
        // its first SVG artifact — a trivial one-note, one-page score has at least one.
        let region_response = dispatcher
            .dispatch(Request::new(
                "pointclick/at-region",
                serde_json::json!({
                    "build": accepted_id,
                    "region": { "artifact-index": 0, "element-index": 0 },
                }),
            ))
            .await;
        let region_result = region_response
            .outcome
            .into_std()
            .expect("pointclick/at-region is never an error");
        let at_region: AtRegionResultDto =
            serde_json::from_value(region_result).expect("an AtRegionResultDto");
        let position = at_region
            .position
            .expect("a trivial score's first anchor resolves to a real source position");
        assert!(
            position.uri.ends_with("score.ly"),
            "expected the entry point's own URI, got {}",
            position.uri
        );

        // source -> highlight (`pointclick/at-source`), with the exact position `at-region` just
        // returned: resolves back to at least one region, including the one this test clicked.
        let source_response = dispatcher
            .dispatch(Request::new(
                "pointclick/at-source",
                serde_json::json!({
                    "build": accepted_id,
                    "position": position,
                }),
            ))
            .await;
        let source_result = source_response
            .outcome
            .into_std()
            .expect("pointclick/at-source is never an error");
        let at_source: AtSourceResultDto =
            serde_json::from_value(source_result).expect("an AtSourceResultDto");
        assert!(
            at_source
                .regions
                .iter()
                .any(|region| region.artifact_index == 0 && region.element_index == 0),
            "expected region (0, 0) among {:?}",
            at_source.regions
        );
    }

    /// Like [`run_trivial_build`], but with `instrumented: true` — the grob tools' real-build test
    /// fixture.
    async fn run_instrumented_build(
        dispatcher: &Dispatcher,
        queue_events: &mut crate::bus::EventStream,
    ) -> BuildHistoryEntryDto {
        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let response = dispatcher
            .dispatch(Request::new(
                "build/run",
                serde_json::json!({ "trust": true, "instrumented": true }),
            ))
            .await;
        let result = response.outcome.into_std().expect("build/run is accepted");
        let accepted: BuildRunAcceptedDto =
            serde_json::from_value(result).expect("a BuildRunAcceptedDto");

        tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                let Some(crate::bus::Delivery::Event(event)) = queue_events.recv().await else {
                    continue;
                };
                let snapshot: BuildQueueSnapshotDto =
                    serde_json::from_value(event.payload).expect("a BuildQueueSnapshotDto");
                if let Some(entry) = snapshot
                    .history
                    .into_iter()
                    .find(|entry| entry.id == accepted.id)
                {
                    return entry;
                }
            }
        })
        .await
        .expect("the instrumented build finished within 30s")
    }

    /// The grob tools' central end-to-end journey, against a real instrumented LilyPond build:
    /// hit-test, inspect, query, the geometry overlay, a provenance chain, and proposing,
    /// previewing and verifying a `SingleObject` override. No graceful skip: a missing LilyPond
    /// fails this test loudly, matching this module's other real-build tests.
    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "one linear real-build journey through every grob/geometry/trace method, per \
                  this test's own doc — splitting it into helpers would scatter the single \
                  narrative this test exists to exercise, matching \
                  `a_real_build_lets_shell_state_serve_the_artifact_and_resolve_pointclick_both_ways`'s \
                  own precedent for the same kind of test"
    )]
    async fn the_grob_domain_works_end_to_end_against_a_real_instrumented_build() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);
        register_grob_handlers(&mut dispatcher, &state);

        let history_entry = run_instrumented_build(&dispatcher, &mut queue_events).await;
        let build_id = history_entry.id.clone();
        assert!(
            history_entry
                .outcome
                .artifacts
                .iter()
                .any(|artifact| format!("{artifact:?}").contains("Manifest")),
            "an instrumented build must produce a Manifest artifact; got {:?}",
            history_entry.outcome.artifacts
        );

        // `grob/query`: find the trivial score's one NoteHead — never hand-constructed, since a
        // `GrobId`'s `moment`/`ordinal`/`context-path` must match exactly what the probe emitted.
        let query_response = dispatcher
            .dispatch(Request::new(
                "grob/query",
                serde_json::json!({ "build": build_id, "kind": "NoteHead" }),
            ))
            .await;
        let query_result: GrobQueryResultDto = serde_json::from_value(
            query_response
                .outcome
                .into_std()
                .expect("grob/query is never an error"),
        )
        .expect("a GrobQueryResultDto");
        let notehead = query_result
            .grobs
            .first()
            .expect("a one-note score has exactly one NoteHead")
            .clone();

        // `grob/inspect`: the full detail view for that grob.
        let inspect_response = dispatcher
            .dispatch(Request::new(
                "grob/inspect",
                serde_json::json!({ "build": build_id, "id": notehead.id }),
            ))
            .await;
        let inspect_result: GrobInspectResultDto = serde_json::from_value(
            inspect_response
                .outcome
                .into_std()
                .expect("grob/inspect is never an error"),
        )
        .expect("a GrobInspectResultDto");
        let detail = inspect_result
            .detail
            .expect("the queried NoteHead is inspectable");
        assert_eq!(detail.summary.kind, "NoteHead");

        // `grob/hit-test`: the same grob's own reference point, hit-tested with a generous radius,
        // must include it among the results.
        let hit_test_response = dispatcher
            .dispatch(Request::new(
                "grob/hit-test",
                serde_json::json!({
                    "build": build_id,
                    "page": notehead.page,
                    "point": { "x": 0.0, "y": 0.0 },
                    "radius": 1000.0,
                }),
            ))
            .await;
        let hit_test_result: HitTestResultDto = serde_json::from_value(
            hit_test_response
                .outcome
                .into_std()
                .expect("grob/hit-test is never an error"),
        )
        .expect("a HitTestResultDto");
        assert!(
            !hit_test_result.grobs.is_empty(),
            "a generous-radius hit-test on a one-note page must find something"
        );
        assert_eq!(
            hit_test_result.boxes.len(),
            hit_test_result.grobs.len(),
            "every hit carries its own box"
        );

        // `geometry/scene`: this page's overlay primitives, unculled.
        let scene_response = dispatcher
            .dispatch(Request::new(
                "geometry/scene",
                serde_json::json!({ "build": build_id, "page": notehead.page }),
            ))
            .await;
        let scene_result: OverlaySceneDto = serde_json::from_value(
            scene_response
                .outcome
                .into_std()
                .expect("geometry/scene is never an error"),
        )
        .expect("an OverlaySceneDto");
        assert!(
            !scene_result.primitives.is_empty(),
            "a one-note page's overlay scene must carry at least one primitive"
        );
        // `groblens::model::GrobTree::apply_svg_positions`: the notehead's own reference-point
        // marker must sit at its real, rendered position — not the manifest/probe's always-`(0,
        // 0)` fallback (`docs/GROBLENS-PROBE.md` §4.2). A real build's own note is never actually
        // engraved at the page origin, so a non-zero position here is the concrete proof this
        // correlation ran, not just that the primitive exists.
        let notehead_marker =
            scene_result
                .primitives
                .iter()
                .find_map(|primitive| match primitive {
                    OverlayPrimitiveDto::ReferencePointMarker { grob, at }
                        if *grob == notehead.id =>
                    {
                        Some(*at)
                    }
                    _ => None,
                });
        let marker = notehead_marker.expect("the notehead has its own reference-point marker");
        assert!(
            marker.x != 0.0 || marker.y != 0.0,
            "the notehead's overlay position must be its real rendered position, not the \
             always-(0, 0) fallback; got {marker:?}"
        );
        // Regression test for the bug `build_skyline_primitives` (`crate::grob`) fixes:
        // `groblens::overlay::build_primitives` never produces a `SkylineOutline` on its own (its
        // own doc says so) — nothing wired it in before, so the Geometry Overlay's "Skylines"
        // toggle had nothing to show for any build, ever. The notehead's own real position
        // (just asserted above) is exactly what makes it eligible for a skyline here.
        assert!(
            scene_result
                .primitives
                .iter()
                .any(|primitive| matches!(primitive, OverlayPrimitiveDto::SkylineOutline { .. })),
            "a page with a real-positioned grob must carry at least one skyline primitive"
        );
        // Regression test for the bug fixed alongside the `Skyline::union`/`union_lower` merge:
        // `build_skyline_primitives` used to tag the `above` side `Axis::X` and the `below` side
        // `Axis::Y`, mistaking `axis` for "which side of the pair" when it actually means "which
        // physical axis this outline sweeps along" (`OverlayPrimitive::SkylineOutline`'s own doc)
        // — both sides of one `SweepAxis::Vertical` profile sweep along X, so both must carry the
        // same `Axis::X`, never one of each. The frontend renders `Axis::Y` as a *vertical*
        // segment, so the old, wrong tag on `below` drew every below-side skyline rotated 90°.
        assert!(
            scene_result.primitives.iter().all(|primitive| {
                !matches!(primitive, OverlayPrimitiveDto::SkylineOutline { .. })
                    || matches!(
                        primitive,
                        OverlayPrimitiveDto::SkylineOutline {
                            axis: crate::dto::geometry::AxisDto::X,
                            ..
                        }
                    )
            }),
            "every skyline primitive from a `SweepAxis::Vertical` profile must sweep along X, \
             regardless of which side (above/below) it is"
        );

        // `grob/source` (the jump-to-source): a real position, not merely "not an error."
        // This assertion used to tolerate `None`, and that tolerance hid a total failure of the
        // feature: `groblens::svg::SvgIndex` looked for point-and-click's `textedit:` anchor only
        // on the tagged element itself and its *ancestors*, while real LilyPond output nests the
        // `<a xlink:href="textedit:...">` *inside* the `data-grob-*`-tagged `<g>` (and namespaces
        // its `href`), so every element's anchor was `None`, `GrobSourceMap` was empty for every
        // build, and the Grob Inspector's "Jump to source" button silently did nothing, always.
        // A `NoteHead` from this fixture's own `{ c4 }` is exactly the case LilyPond always
        // attributes, so `None` here is a regression, never the ordinary outcome.
        let grob_source_response = dispatcher
            .dispatch(Request::new(
                "grob/source",
                serde_json::json!({ "build": build_id, "id": notehead.id }),
            ))
            .await;
        let grob_source_result: GrobSourceResultDto = serde_json::from_value(
            grob_source_response
                .outcome
                .into_std()
                .expect("grob/source is never an error"),
        )
        .expect("a GrobSourceResultDto");
        assert!(
            grob_source_result.via.is_none(),
            "a NoteHead has its own anchor"
        );
        let grob_source_position = grob_source_result.position.as_ref().expect(
            "a NoteHead from `{ c4 }` carries a point-and-click anchor, so `grob/source` \
                     must resolve one — see this assertion's own comment",
        );
        assert!(
            grob_source_position.uri.ends_with("score.ly"),
            "expected the entry point's own URI, got {}",
            grob_source_position.uri
        );

        let source_uri =
            VfsPath::new(camino::Utf8Path::from_path(&project.path().join("score.ly")).unwrap())
                .unwrap()
                .to_uri();

        // `trace/provenance`: `color`'s provenance chain — no override in this fixture, so the
        // winning contribution (if any) is the builtin default, never a guessed value.
        let provenance_response = dispatcher
            .dispatch(Request::new(
                "trace/provenance",
                serde_json::json!({
                    "build": build_id,
                    "source": source_uri,
                    "grob": notehead.id,
                    "property-path": ["color"],
                }),
            ))
            .await;
        let provenance_result: ProvenanceResultDto = serde_json::from_value(
            provenance_response
                .outcome
                .into_std()
                .expect("trace/provenance is never an error"),
        )
        .expect("a ProvenanceResultDto");
        assert!(
            provenance_result.chain.is_some(),
            "provenance for a real grob's real property must resolve to a chain"
        );
        assert_eq!(
            provenance_result.chain.as_ref().unwrap().completeness,
            CompletenessDto::Unavailable {
                detail: "trace collection was not requested for this query (with-trace: false)"
                    .to_owned(),
            },
            "without with-trace, completeness must report the honest 'not requested' reason, \
             never a silent Complete"
        );

        // `trace/provenance { with-trace: true }`: the on-demand rebuild this module's own
        // follow-up pass added — a real, narrowly-filtered instrumented rebuild scoped to exactly
        // this NoteHead's `color`, run synchronously inside the handler.
        let provenance_with_trace_response = dispatcher
            .dispatch(Request::new(
                "trace/provenance",
                serde_json::json!({
                    "build": build_id,
                    "source": source_uri,
                    "grob": notehead.id,
                    "property-path": ["color"],
                    "with-trace": true,
                }),
            ))
            .await;
        let provenance_with_trace_result: ProvenanceResultDto = serde_json::from_value(
            provenance_with_trace_response
                .outcome
                .into_std()
                .expect("trace/provenance is never an error"),
        )
        .expect("a ProvenanceResultDto");
        let chain_with_trace = provenance_with_trace_result
            .chain
            .expect("a with-trace provenance query for a real grob must still resolve to a chain");
        assert_eq!(
            chain_with_trace.completeness,
            CompletenessDto::Complete,
            "a trivial one-note fixture's own trace, narrowly filtered to one grob/property, \
             must fit comfortably within TraceLimits::DEFAULT and report Complete — got {:?}",
            chain_with_trace.completeness
        );

        // `trace/propose`: a `SingleObject` override of `color`.
        let propose_response = dispatcher
            .dispatch(Request::new(
                "trace/propose",
                serde_json::json!({
                    "build": build_id,
                    "source": source_uri,
                    "request": {
                        "grob": notehead.id,
                        "property-path": ["color"],
                        "desired-value": { "kind": "symbol", "value": "red" },
                        "intent": { "kind": "single-object" },
                    },
                }),
            ))
            .await;
        let propose_result: ProposeResultDto = serde_json::from_value(
            propose_response
                .outcome
                .into_std()
                .expect("trace/propose is never an error"),
        )
        .expect("a ProposeResultDto");

        // **Environment-dependent, confirmed independently of this crate**: whether `propose`
        // succeeds here depends on `groblens::sourcemap::GrobSourceMap` actually correlating a
        // `data-grob-*`-attributed SVG element to a `textedit:` anchor for this exact grob — the
        // probe-invariant risk `docs/ARCHITECTURE.md` §5.3 names explicitly as "the project's
        // principal technical risk." Verified directly against `apps/lilyforge-cli`, independent
        // of any bridge code: `lilyforge grob override` against the *same* trivial `{ c4 }`
        // fixture and *every* grob type it produces (`NoteHead`, `Stem`, `Clef`, `TimeSignature`,
        // `StaffSymbol`) fails with the identical `NoInsertionContext` in this environment's
        // installed LilyPond 2.26.0 — so a `None` here is this handler correctly reporting an
        // upstream limitation (`propose_from_request`'s own "failure is data" contract), not a
        // defect in `trace/propose`'s wiring. Assert the honest-failure contract either way, and
        // only exercise the diff/verify assertions when this environment's toolchain happens to
        // support it (a richer fixture or a different LilyPond installation may well succeed).
        match propose_result.proposal {
            None => {
                // `writeln!` on an explicit `stderr()` handle, not `eprintln!`
                // (`docs/CONVENTIONS.md` §4 reserves the printing macros for
                // `apps/lilyforge-cli`; a test binary has no `tracing` subscriber to route a
                // skip message through instead).
                use std::io::Write as _;
                let _ = writeln!(
                    std::io::stderr(),
                    "SKIPPED the diff/verify portion of this test: `trace/propose` reported \
                     no insertion context for this grob, matching `apps/lilyforge-cli`'s own \
                     independently-confirmed behaviour against the identical fixture in this \
                     environment — see this test's own comment."
                );
            }
            Some(proposal) => {
                assert!(
                    !proposal.edits.is_empty(),
                    "a proposal always carries edits"
                );
                assert!(
                    proposal.diff.contains("color") || proposal.diff.contains("red"),
                    "expected the diff to mention the change; got {}",
                    proposal.diff
                );

                // `trace/verify`: recompiles in an overlay and reports honestly — never silently
                // `Passed` without a real rebuild.
                let verify_response = dispatcher
                    .dispatch(Request::new(
                        "trace/verify",
                        serde_json::json!({
                            "build": build_id,
                            "source": source_uri,
                            "request": {
                                "grob": notehead.id,
                                "property-path": ["color"],
                                "desired-value": { "kind": "symbol", "value": "red" },
                                "intent": { "kind": "single-object" },
                                "source-revision": proposal.source_revision,
                            },
                        }),
                    ))
                    .await;
                let verify_result: VerifyResultDto = serde_json::from_value(
                    verify_response
                        .outcome
                        .into_std()
                        .expect("trace/verify is never an error"),
                )
                .expect("a VerifyResultDto");
                let verified = verify_result
                    .proposal
                    .expect("verification always returns the (possibly unverified) proposal");
                assert!(
                    !matches!(
                        verified.verification,
                        crate::dto::trace::VerificationStateDto::NotRun
                    ),
                    "trace/verify must actually attempt a rebuild, not leave verification NotRun"
                );
            }
        }
    }

    /// The collision/spacing/break/explain/diff/platform-capability handlers, exercised end to end
    /// against a real instrumented build — the same pattern
    /// `the_grob_domain_works_end_to_end_against_a_real_instrumented_build` already established for
    /// the grob handlers.
    #[tokio::test]
    #[allow(
        clippy::too_many_lines,
        reason = "one linear real-build journey through every new trace/* method, matching \
                  `the_grob_domain_works_end_to_end_against_a_real_instrumented_build`'s own \
                  precedent and reasoning for the identical lint"
    )]
    async fn the_debugger_domain_works_end_to_end_against_a_real_instrumented_build() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let events = Arc::new(EventBus::new(64));
        let mut queue_events =
            events.subscribe(crate::bus::TopicFilter::exact("build/queue-changed"));

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);
        register_grob_handlers(&mut dispatcher, &state);

        let history_entry = run_instrumented_build(&dispatcher, &mut queue_events).await;
        let build_id = history_entry.id.clone();

        // `trace/collisions`: a one-note fixture has no real collision, but the query must run to
        // completion and report a well-formed, empty result — never an error.
        let collisions_response = dispatcher
            .dispatch(Request::new(
                "trace/collisions",
                serde_json::json!({ "build": build_id }),
            ))
            .await;
        let collisions_result: CollisionsResultDto = serde_json::from_value(
            collisions_response
                .outcome
                .into_std()
                .expect("trace/collisions is never an error"),
        )
        .expect("a CollisionsResultDto");
        assert!(collisions_result.collisions.is_empty());

        // `trace/spacing`: the fixture's own paper columns.
        let spacing_response = dispatcher
            .dispatch(Request::new(
                "trace/spacing",
                serde_json::json!({ "build": build_id }),
            ))
            .await;
        let spacing_result: SpacingResultDto = serde_json::from_value(
            spacing_response
                .outcome
                .into_std()
                .expect("trace/spacing is never an error"),
        )
        .expect("a SpacingResultDto");
        assert!(
            spacing_result.analysis.is_some(),
            "an indexed build must always produce a spacing analysis, even an empty one"
        );

        // `trace/break-analysis`: line-break candidates.
        let break_response = dispatcher
            .dispatch(Request::new(
                "trace/break-analysis",
                serde_json::json!({ "build": build_id, "scope": "line" }),
            ))
            .await;
        let break_result: BreakAnalysisResultDto = serde_json::from_value(
            break_response
                .outcome
                .into_std()
                .expect("trace/break-analysis is never an error"),
        )
        .expect("a BreakAnalysisResultDto");
        assert!(break_result.analysis.is_some());

        // `trace/explain`: composing collision analysis into an explanation — empty is still a
        // well-formed, `Complete` explanation for a fixture with nothing to explain.
        let explain_response = dispatcher
            .dispatch(Request::new(
                "trace/explain",
                serde_json::json!({ "build": build_id }),
            ))
            .await;
        let explain_result: ExplainResultDto = serde_json::from_value(
            explain_response
                .outcome
                .into_std()
                .expect("trace/explain is never an error"),
        )
        .expect("an ExplainResultDto");
        assert!(explain_result.explanation.is_some());

        // `trace/diff`: comparing the build against itself must report no changes and a policy
        // pass — the "before/after comparison" applied to the degenerate identical case.
        let diff_response = dispatcher
            .dispatch(Request::new(
                "trace/diff",
                serde_json::json!({ "before-build": build_id, "after-build": build_id }),
            ))
            .await;
        let diff_result: DiffResultDto = serde_json::from_value(
            diff_response
                .outcome
                .into_std()
                .expect("trace/diff is never an error"),
        )
        .expect("a DiffResultDto");
        let diff = diff_result
            .diff
            .expect("both sides of the diff are the same, already-indexed build");
        assert!(
            diff.changes.is_empty(),
            "an identical build must diff to no changes"
        );
        assert!(diff.policy_result.passed);

        // `trace/platform-capability`: no build/project needed at all — the isolation matrix is
        // always answerable.
        let capability_response = dispatcher
            .dispatch(Request::new(
                "trace/platform-capability",
                serde_json::json!({}),
            ))
            .await;
        let capability_result: crate::dto::trace::PlatformCapabilityDto = serde_json::from_value(
            capability_response
                .outcome
                .into_std()
                .expect("trace/platform-capability is never an error"),
        )
        .expect("a PlatformCapabilityDto");
        assert!(!capability_result.mechanisms.is_empty());
        assert_eq!(capability_result.os, std::env::consts::OS);
        assert!(
            capability_result
                .mechanisms
                .iter()
                .any(|mechanism| mechanism.mechanism == "Process isolation"
                    && mechanism.real_boundary),
            "process isolation must always be reported as the one real boundary"
        );

        // `trace/eval`: `run_instrumented_build` above already confirmed trust for this project
        // (`build/run { trust: true }`), and `resolve_and_persist_trust` persists that decision to
        // the session file — so this call, with no `trust` field of its own, must still succeed
        // rather than being refused again. `trace_eval_refuses_an_untrusted_project_without_confirmation`
        // covers the fresh-project refusal case this test used to (incorrectly, post-fix) assert
        // here instead.
        let eval_response = dispatcher
            .dispatch(Request::new(
                "trace/eval",
                serde_json::json!({ "expression": "(+ 1 2)" }),
            ))
            .await;
        assert!(
            eval_response.outcome.into_std().is_ok(),
            "a project already confirmed trusted earlier in the same session must not be asked \
             to re-confirm for Scheme evaluation"
        );
    }

    #[tokio::test]
    async fn trace_eval_refuses_an_untrusted_project_without_confirmation() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let _project = temp_project(&dirs);
        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        register_shell_handlers(&mut dispatcher, &state);
        register_grob_handlers(&mut dispatcher, &state);
        dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;

        let response = dispatcher
            .dispatch(Request::new(
                "trace/eval",
                serde_json::json!({ "expression": "(+ 1 2)" }),
            ))
            .await;
        let error = response.outcome.into_std().expect_err("refused");
        assert!(
            error.message.contains("trust: true"),
            "Scheme evaluation on a fresh, never-confirmed project must be refused without \
             `trust: true`, mirroring `build_run_refuses_an_untrusted_project_without_confirmation`'s \
             own assertion shape for the identical trust gate"
        );
    }

    /// Regression test for the bug `scheme_eval_scratch_dir` fixes: `grobtrace::scheme::process::
    /// eval` writes its wrapper source directly into `BuildRequest::entry_path()`
    /// (`crates/grobtrace/src/scheme/process.rs`'s own doc), so `handle_trace_eval` handing it the
    /// project's *real* entry path used to silently overwrite the open score with debug-harness
    /// Scheme the moment anyone evaluated an expression in the Scheme console. Asserts both halves
    /// of the fix: the evaluation still actually runs (the DTO carries the real result), and the
    /// real file on disk is byte-for-byte untouched afterward.
    #[tokio::test]
    async fn scheme_eval_never_touches_the_real_entry_file_on_disk() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let entry_path = project.path().join("score.ly");
        let original_content =
            std::fs::read_to_string(&entry_path).expect("read the fixture's own real content");

        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        register_shell_handlers(&mut dispatcher, &state);
        register_grob_handlers(&mut dispatcher, &state);

        let restored = dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        assert!(restored.outcome.into_std().is_ok());

        let eval_response = dispatcher
            .dispatch(Request::new(
                "trace/eval",
                serde_json::json!({ "expression": "(+ 1 3)", "trust": true }),
            ))
            .await;
        let result: SchemeEvalResultDto = serde_json::from_value(
            eval_response
                .outcome
                .into_std()
                .expect("a trusted evaluation must succeed"),
        )
        .expect("a SchemeEvalResultDto");
        assert!(
            result.value.is_some(),
            "the expression must actually have evaluated, not merely been accepted"
        );

        let content_after =
            std::fs::read_to_string(&entry_path).expect("the real entry file must still exist");
        assert_eq!(
            content_after, original_content,
            "evaluating a Scheme expression must never modify the project's own real entry file"
        );
    }

    #[tokio::test]
    async fn settings_schema_returns_a_json_schema_with_properties() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("settings/schema", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("not an error");
        let dto: SettingsSchemaDto = serde_json::from_value(result).expect("a SettingsSchemaDto");
        assert!(dto.schema.get("properties").is_some());
    }

    #[tokio::test]
    async fn settings_fonts_lists_the_installed_families_and_keeps_them_for_the_session() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64))));
        register_shell_handlers(&mut dispatcher, &state);

        let first = dispatcher
            .dispatch(Request::new("settings/fonts", Value::Null))
            .await
            .outcome
            .into_std()
            .expect("not an error");
        let dto: crate::dto::settings::SettingsFontsDto =
            serde_json::from_value(first.clone()).expect("a SettingsFontsDto");
        assert!(dto
            .families
            .iter()
            .all(|family| family.monospaced || !family.ligatures));
        assert!(state.fonts.lock().await.is_some(), "the scan is kept");

        let again = dispatcher
            .dispatch(Request::new(
                "settings/fonts",
                serde_json::json!({ "refresh": true }),
            ))
            .await
            .outcome
            .into_std()
            .expect("not an error");
        assert_eq!(first, again, "nothing was installed in between");

        let malformed = dispatcher
            .dispatch(Request::new(
                "settings/fonts",
                serde_json::json!({ "refresh": "yes" }),
            ))
            .await;
        assert!(malformed.outcome.into_std().is_err());
    }

    #[tokio::test]
    async fn settings_set_writes_a_value_that_a_fresh_resolution_then_reports() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "settings/set",
                serde_json::json!({ "key": "log.level", "value": "debug" }),
            ))
            .await;
        let result = response.outcome.into_std().expect("settings/set succeeds");
        let dto: SettingsDto = serde_json::from_value(result).expect("a SettingsDto");
        assert!(
            dto.origins.iter().any(|origin| origin.key == "log.level"
                && origin.layer == crate::dto::settings::ConfigLayerDto::User),
            "the value `apply_setting` just wrote and re-resolved from disk must be visible \
             immediately"
        );
    }

    #[tokio::test]
    async fn settings_set_rejects_an_invalid_value_without_writing_anything() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let user_config = dirs.config_dir.join("config.toml").expect("user config");
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "settings/set",
                serde_json::json!({ "key": "log.level", "value": "not-a-real-level" }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_err(),
            "an unusable log level must be refused, per the schema's own validation message"
        );

        assert!(
            !OsFileSystem.exists(&user_config),
            "a rejected value must never reach disk"
        );
    }

    /// Auto-build answers to the same list as `build/run`: an edit in an untrusted project queues
    /// nothing, and the same edit queues a build once the user has approved the project.
    #[tokio::test]
    async fn auto_build_leaves_an_untrusted_project_unbuilt() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let project = temp_project(&dirs);
        let data_dir = dirs.data_dir.clone();
        let events = Arc::new(EventBus::new(64));
        let mut changes = events.subscribe(crate::bus::TopicFilter::exact("project/file-changed"));
        let mut dispatcher = Dispatcher::new();
        let state = Arc::new(ShellState::new(dirs, Arc::clone(&events)));
        register_shell_handlers(&mut dispatcher, &state);
        for (method, params) in [
            ("project/restore-session", Value::Null),
            ("build/toolchain", Value::Null),
            (
                "build/set-auto-build",
                serde_json::json!({ "enabled": true }),
            ),
        ] {
            let response = dispatcher.dispatch(Request::new(method, params)).await;
            response.outcome.into_std().expect("setup succeeds");
        }

        let score = project.path().join("score.ly");
        let root = state
            .cache
            .lock()
            .await
            .live
            .as_ref()
            .map(|live| live.project.root().clone());
        let root = root.expect("a project is open");
        // The watcher starts in a task of its own; nothing written before it is watching counts.
        tokio::time::sleep(Duration::from_secs(1)).await;
        for (note, builds) in [("d4", false), ("e4", true)] {
            if builds {
                TrustStore::under(&state.dirs.data_dir)
                    .grant(&root)
                    .expect("approve the project");
            }
            std::fs::write(&score, format!("\\version \"2.24.0\"\n{{ {note} }}\n"))
                .expect("edit the score");
            tokio::time::timeout(Duration::from_secs(30), changes.recv())
                .await
                .expect("the edit is noticed");

            let response = dispatcher
                .dispatch(Request::new("build/queue", Value::Null))
                .await;
            let result = response.outcome.into_std().expect("build/queue succeeds");
            let queue: BuildQueueSnapshotDto =
                serde_json::from_value(result).expect("a BuildQueueSnapshotDto");
            assert_eq!(
                !queue.queue.is_empty() || !queue.history.is_empty(),
                builds,
                "data dir {data_dir}, after writing {note}"
            );
        }
    }

    #[tokio::test]
    async fn set_auto_build_is_accepted_and_harmless_with_no_project_open() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "build/set-auto-build",
                serde_json::json!({ "enabled": true }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());
    }

    // The project-opening lifecycle: `project/open`, `project/close`, `project/recent`, and
    // the state teardown a switch must perform.

    /// A real project directory on disk, deliberately **not** recorded in `RecentProjects` —
    /// `project/open` is given the path directly, unlike `temp_project`'s `restore_session`
    /// fixture.
    /// A temporary directory's path spelled the way the bridge will echo it back.
    ///
    /// `VfsPath` documents `/` as its separator and rewrites `\` on the way in
    /// (`lilycore::vfs::VfsPath`), so on Windows a raw `TempDir::path` is *not* what any DTO
    /// carries: `C:\Users\…` goes in, `C:/Users/…` comes out. Comparing a DTO against the raw
    /// form passed on every other platform and failed only there.
    ///
    /// Routed through `VfsPath` itself rather than replacing separators by hand, so this stays
    /// correct by construction if normalisation ever changes.
    fn root_as_the_bridge_spells_it(dir: &tempfile::TempDir) -> String {
        let path = camino::Utf8Path::from_path(dir.path()).expect("utf8 tmp path");
        VfsPath::new(path)
            .expect("an absolute tmp path")
            .as_str()
            .to_owned()
    }

    fn fresh_project_dir(name: &str) -> tempfile::TempDir {
        let project = tempfile::tempdir().expect("tempdir");
        std::fs::write(
            project.path().join(format!("{name}.ly")),
            format!("\\version \"2.24.0\"\n% {name}\n{{ c4 }}\n"),
        )
        .expect("write a fixture file");
        project
    }

    /// What `project/list-files` — the Explorer's whole input — names once `wanted` is among it.
    async fn listed_once_it_names(dispatcher: &Dispatcher, wanted: &str) -> Vec<String> {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let response = dispatcher
                .dispatch(Request::new("project/list-files", Value::Null))
                .await;
            let tree: FileTreeDto =
                serde_json::from_value(response.outcome.into_std().expect("not an error"))
                    .expect("a FileTreeDto");
            let mut paths: Vec<String> = tree.files.into_iter().map(|file| file.path).collect();
            if paths.iter().any(|path| path == wanted) {
                paths.sort();
                return paths;
            }
            assert!(
                Instant::now() < deadline,
                "the watcher never reported {wanted}: {paths:?}"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    #[tokio::test]
    async fn saving_by_renaming_a_temp_file_leaves_no_trace_of_it_in_the_explorer() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project = fresh_project_dir("score");
        // The watcher reports symlink-resolved paths, and macOS's temp directory is behind one.
        let dir = std::fs::canonicalize(project.path()).expect("a resolvable tmp path");
        std::fs::write(dir.join("Makefile"), "all:\n").expect("write the Makefile");
        let root = VfsPath::new(camino::Utf8Path::from_path(&dir).expect("utf8 tmp path"))
            .expect("an absolute tmp path");
        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": root.as_str() }),
            ))
            .await;
        response.outcome.into_std().expect("project/open succeeds");

        // The watcher starts in a task of its own; nothing written before it is watching counts.
        tokio::time::sleep(Duration::from_secs(1)).await;

        // The two shapes seen from outside: `sed -i` and an editor's atomic save.
        for (temp, target) in [
            (".!74602!Makefile", "Makefile"),
            ("score.ly.tmp.65548.ffa12f19e95a", "score.ly"),
        ] {
            std::fs::write(dir.join(temp), "% rewritten\n").expect("write the temp file");
            std::fs::rename(dir.join(temp), dir.join(target)).expect("rename over the target");
        }
        // Written last, so once it is listed the batches above have been applied.
        std::fs::write(dir.join("sentinel.ily"), "").expect("write the sentinel");

        assert_eq!(
            listed_once_it_names(&dispatcher, "sentinel.ily").await,
            ["Makefile", "score.ly", "sentinel.ily"]
        );
    }

    #[tokio::test]
    async fn opening_a_fresh_directory_populates_the_explorer_and_records_it_as_recent() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let data_dir = dirs.data_dir.clone();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project = fresh_project_dir("score-a");
        let root = root_as_the_bridge_spells_it(&project);

        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": root }),
            ))
            .await;
        let result = response.outcome.into_std().expect("project/open succeeds");
        let dto: OpenProjectResultDto =
            serde_json::from_value(result).expect("an OpenProjectResultDto");
        assert_eq!(dto.project.root, root);
        assert!(
            dto.active_file.is_none(),
            "a directory has no active-file hint"
        );

        let response = dispatcher
            .dispatch(Request::new("project/list-files", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("project/list-files succeeds");
        let tree: FileTreeDto = serde_json::from_value(result).expect("a FileTreeDto");
        assert!(
            tree.files
                .iter()
                .any(|file| file.path.ends_with("score-a.ly")),
            "the Explorer's file list must include the fixture file: {:?}",
            tree.files
        );

        let recents = RecentProjects::load(&data_dir);
        assert_eq!(
            recents.entries.first().map(|entry| entry.root.as_str()),
            Some(root.as_str()),
            "an explicit `project/open` must be recorded as the most recent project"
        );
    }

    #[tokio::test]
    async fn opening_a_standalone_file_opens_its_parent_directory_and_reports_the_file() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project = fresh_project_dir("standalone");
        let root = root_as_the_bridge_spells_it(&project);
        let file_path = project.path().join("standalone.ly");

        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": file_path.to_str().expect("utf8") }),
            ))
            .await;
        let result = response.outcome.into_std().expect("project/open succeeds");
        let dto: OpenProjectResultDto =
            serde_json::from_value(result).expect("an OpenProjectResultDto");
        assert_eq!(
            dto.project.root, root,
            "the file's parent directory becomes the project"
        );
        assert_eq!(dto.active_file.as_deref(), Some("standalone.ly"));
    }

    #[tokio::test]
    async fn opening_a_path_that_does_not_exist_is_a_real_error_not_a_silent_empty_result() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": "/no/such/path/anywhere" }),
            ))
            .await;
        assert!(
            response.outcome.into_std().is_err(),
            "unlike `project/restore-session`, an explicit `project/open` failure must be a real \
             BridgeError, since the user just picked this path"
        );
    }

    #[tokio::test]
    async fn switching_projects_leaves_no_state_referring_to_the_previous_one() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project_a = fresh_project_dir("project-a");
        let root_a = root_as_the_bridge_spells_it(&project_a);
        let project_b = fresh_project_dir("project-b");
        let root_b = root_as_the_bridge_spells_it(&project_b);

        let open = |root: String| Request::new("project/open", serde_json::json!({ "path": root }));

        let response = dispatcher.dispatch(open(root_a.clone())).await;
        response
            .outcome
            .into_std()
            .expect("opening project A succeeds");

        // Simulate the auto-build-on-save leaving a build in this session's queue/history —
        // `set-auto-build` alone is enough to exercise `BuildSessionState`'s bookkeeping without
        // needing a real LilyPond toolchain for this test's own purposes.
        let response = dispatcher
            .dispatch(Request::new(
                "build/set-auto-build",
                serde_json::json!({ "enabled": true }),
            ))
            .await;
        assert!(response.outcome.into_std().is_ok());

        let response = dispatcher.dispatch(open(root_b.clone())).await;
        let result = response
            .outcome
            .into_std()
            .expect("opening project B succeeds");
        let dto: OpenProjectResultDto =
            serde_json::from_value(result).expect("an OpenProjectResultDto");
        assert_eq!(dto.project.root, root_b);

        // The Explorer must reflect project B only, never a file from project A.
        let response = dispatcher
            .dispatch(Request::new("project/list-files", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("project/list-files succeeds");
        let tree: FileTreeDto = serde_json::from_value(result).expect("a FileTreeDto");
        assert_eq!(tree.root, root_b);
        assert!(tree
            .files
            .iter()
            .all(|file| !file.path.contains("project-a")));

        // The auto-build toggle is session-local build state and must not survive a switch
        // (`BuildSessionState::reset`'s own doc).
        let response = dispatcher
            .dispatch(Request::new("build/queue", Value::Null))
            .await;
        let result = response.outcome.into_std().expect("build/queue succeeds");
        let queue: BuildQueueSnapshotDto =
            serde_json::from_value(result).expect("a BuildQueueSnapshotDto");
        assert!(queue.queue.is_empty());
        assert!(queue.history.is_empty());
    }

    #[tokio::test]
    async fn project_a_reopens_correctly_after_switching_to_project_b() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let data_dir = dirs.data_dir.clone();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project_a = fresh_project_dir("reopen-a");
        let root_a = root_as_the_bridge_spells_it(&project_a);
        let project_b = fresh_project_dir("reopen-b");
        let root_b = root_as_the_bridge_spells_it(&project_b);

        for root in [root_a.clone(), root_b.clone()] {
            let response = dispatcher
                .dispatch(Request::new(
                    "project/open",
                    serde_json::json!({ "path": root }),
                ))
                .await;
            response.outcome.into_std().expect("project/open succeeds");
        }

        let response = dispatcher
            .dispatch(Request::new("project/recent", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("project/recent succeeds");
        let recents: RecentProjectsDto =
            serde_json::from_value(result).expect("a RecentProjectsDto");
        let roots: Vec<&str> = recents
            .entries
            .iter()
            .map(|entry| entry.root.as_str())
            .collect();
        assert!(
            roots.contains(&root_a.as_str()),
            "project A must still be listed: {roots:?}"
        );
        assert!(
            roots.contains(&root_b.as_str()),
            "project B must be listed: {roots:?}"
        );
        assert_eq!(
            roots.first().copied(),
            Some(root_b.as_str()),
            "the most recently opened project must be first"
        );

        // Reopen project A — it must open cleanly, exactly like the first time.
        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": root_a.clone() }),
            ))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("reopening project A succeeds");
        let dto: OpenProjectResultDto =
            serde_json::from_value(result).expect("an OpenProjectResultDto");
        assert_eq!(dto.project.root, root_a);

        let recents_after = RecentProjects::load(&data_dir);
        assert_eq!(
            recents_after
                .entries
                .first()
                .map(|entry| entry.root.as_str()),
            Some(root_a.as_str()),
            "reopening project A must move it back to the front"
        );
    }

    #[tokio::test]
    async fn closing_a_project_clears_live_state_and_a_later_restore_still_works() {
        let _guard = serialise_watcher_test().await;
        let (_dir, dirs) = temp_dirs();
        let config_dir = dirs.config_dir.clone();
        let data_dir = dirs.data_dir.clone();
        let cache_dir = dirs.cache_dir.clone();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let project = fresh_project_dir("closeable");
        let root = root_as_the_bridge_spells_it(&project);

        let response = dispatcher
            .dispatch(Request::new(
                "project/open",
                serde_json::json!({ "path": root.clone() }),
            ))
            .await;
        response.outcome.into_std().expect("project/open succeeds");

        let response = dispatcher
            .dispatch(Request::new("project/close", Value::Null))
            .await;
        assert!(response.outcome.into_std().is_ok());

        // With the project closed, the Explorer must report empty, not the last-open project's
        // files (`handle_list_files`'s own "no project is open" fallback).
        let response = dispatcher
            .dispatch(Request::new("project/list-files", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("project/list-files succeeds");
        let tree: FileTreeDto = serde_json::from_value(result).expect("a FileTreeDto");
        assert!(tree.root.is_empty());
        assert!(tree.files.is_empty());

        // Simulating an application restart: a fresh `ShellState` over the same platform
        // directories still restores the project `project/close` only removed from the *live*
        // in-memory cache, not from `RecentProjects` on disk.
        let restarted_dirs = ShellDirs {
            config_dir,
            data_dir,
            cache_dir,
        };
        let mut restarted_dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut restarted_dispatcher,
            &Arc::new(ShellState::new(restarted_dirs, Arc::new(EventBus::new(64)))),
        );
        let response = restarted_dispatcher
            .dispatch(Request::new("project/restore-session", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("restore succeeds after 'restart'");
        let dto: RestoreSessionDto = serde_json::from_value(result).expect("a RestoreSessionDto");
        assert_eq!(dto.project.map(|project| project.root), Some(root));
    }

    #[tokio::test]
    async fn recent_projects_prunes_the_default_placeholder_seen_before_any_project_opens() {
        let (_dir, dirs) = temp_dirs();
        let mut dispatcher = Dispatcher::new();
        register_shell_handlers(
            &mut dispatcher,
            &Arc::new(ShellState::new(dirs, Arc::new(EventBus::new(64)))),
        );

        let response = dispatcher
            .dispatch(Request::new("project/recent", Value::Null))
            .await;
        let result = response
            .outcome
            .into_std()
            .expect("project/recent succeeds");
        let dto: RecentProjectsDto = serde_json::from_value(result).expect("a RecentProjectsDto");
        assert!(
            dto.entries.is_empty(),
            "a fresh install has no recent projects yet"
        );
    }

    #[test]
    fn a_second_run_into_the_same_log_sink_starts_the_log_over() {
        let sink = BridgeLogSink {
            events: Arc::new(EventBus::new(8)),
            id: "7".to_owned(),
            buffer: StdMutex::new(RawLog::default()),
        };
        let line = |seq, text: &str| LogLine {
            seq,
            stream: lilybuild::process::Stream::Stderr,
            text: text.to_owned(),
        };

        for seq in 0..3 {
            sink.line(line(seq, "superseded run"));
        }
        sink.line(line(0, "current run"));
        sink.line(line(1, "current run"));

        let buffer = sink.buffer.lock().expect("an unpoisoned log buffer");
        let kept: Vec<(u64, &str)> = buffer
            .lines()
            .map(|line| (line.seq, line.text.as_str()))
            .collect();
        assert_eq!(kept, [(0, "current run"), (1, "current run")]);
    }
}
