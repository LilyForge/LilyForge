// SPDX-License-Identifier: MIT OR Apache-2.0

//! The real process manager. `lilytool::exec` is a probe helper for short invocations under ten
//! seconds producing a few kilobytes; this is the one that streams, backpressures, times out,
//! cancels, and kills the whole process tree. See that module's own documentation for the two
//! properties that draw the boundary between it and this one — whole-output buffering versus
//! streaming, and killing only the direct child versus killing the tree — and do not extend
//! `lilytool::exec` to close either gap; extend this module instead.
//!
//! # Why `command-group`
//!
//! Process-tree termination needs a process group and `SIGTERM`/`SIGKILL` on Unix, and a
//! kill-on-close job object on Windows. `command-group` encapsulates both behind one safe API —
//! [`command_group::AsyncCommandGroup::group_spawn`] — which is what lets this crate keep
//! `#![forbid(unsafe_code)]` rather than open the workspace's first `unsafe` block, which would
//! need an ADR nothing here gives grounds for.

use std::collections::BTreeMap;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use command_group::AsyncCommandGroup;
#[cfg(unix)]
use command_group::{Signal, UnixChildExt};
use lilycore::cancel::CancellationToken;
use lilycore::diagnostic::Diagnostic;
use lilycore::id::FileId;
use lilycore::vfs::{resolve_symlinks, CaseSensitivity, OsFileSystem, Vfs, VfsPath};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::artifact::{self, OutputBaseline};
use crate::cmdline::{CommandLine, STRIPPED_ENV_PREFIX};
use crate::error::{BuildError, Result};
use crate::outcome::{BuildOutcome, BuildStatus, Invocation, RawLog, DEFAULT_LOG_CAPACITY};
use crate::parse::{parse_output, BuildMeta, ParseContext};
use crate::progress::{BuildPhase, NullProgressSink, ProgressSink};
use crate::request::BuildRequest;

/// The default timeout for a build.
///
/// Generous: it exists to catch a genuinely hung process, not to bound a slow but working one. A
/// 200-page orchestral score can legitimately take minutes.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

/// How long to wait between `SIGTERM` and `SIGKILL` on Unix.
#[cfg(unix)]
const TERMINATE_GRACE: Duration = Duration::from_secs(5);

/// How many lines may be buffered between the readers and the loop that consumes them before a slow
/// consumer is felt by the producer. Bounded: the child must not be starved and memory must not be
/// unbounded.
const CHANNEL_CAPACITY: usize = 256;

/// Which stream a [`LogLine`] came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "kebab-case"))]
pub enum Stream {
    /// Standard output.
    Stdout,
    /// Standard error.
    Stderr,
}

/// One line of output, tagged with its origin and a monotonic sequence number.
///
/// The sequence number is assigned as lines arrive at the single point that reads both streams'
/// channel, which is what makes interleaving order — the thing a reader actually needs and the
/// thing `-djob-count` produces — recoverable at all. It cannot be reconstructed later from the
/// text alone.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LogLine {
    /// Arrival order, across both streams.
    pub seq: u64,
    /// Which stream it came from.
    pub stream: Stream,
    /// Its text, without a trailing line terminator.
    pub text: String,
}

/// Receives log lines as a build runs.
pub trait LogSink: Send + Sync {
    /// One more line arrived.
    fn line(&self, line: LogLine);
}

/// A [`LogSink`] that discards everything.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullLogSink;

impl LogSink for NullLogSink {
    fn line(&self, _line: LogLine) {}
}

/// Runs one build.
pub struct Builder {
    log_sink: Arc<dyn LogSink>,
    progress_sink: Arc<dyn ProgressSink>,
    log_capacity: usize,
    extra_env: Vec<(String, String)>,
}

impl std::fmt::Debug for Builder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Builder")
            .field("log_capacity", &self.log_capacity)
            .finish_non_exhaustive()
    }
}

impl Default for Builder {
    fn default() -> Self {
        Self::new()
    }
}

/// Everything gathered while the child ran, independent of how it ended.
struct Streamed {
    lines: Vec<LogLine>,
    phases: Vec<(BuildPhase, Duration)>,
    raw_log: RawLog,
}

/// The reason the read/select loop stopped.
enum ProcessOutcome {
    /// The child exited on its own (or its exit could not be read), with this code.
    Exited(Option<i32>),
    /// The token fired.
    Cancelled,
    /// The deadline passed.
    TimedOut,
}

impl Builder {
    /// A builder with no sinks and the default log capacity.
    #[must_use]
    pub fn new() -> Self {
        Self {
            log_sink: Arc::new(NullLogSink),
            progress_sink: Arc::new(NullProgressSink),
            log_capacity: DEFAULT_LOG_CAPACITY,
            extra_env: Vec::new(),
        }
    }

    /// Stream every log line to `sink` as it arrives, live rather than only at the end.
    #[must_use]
    pub fn with_log_sink(mut self, sink: Arc<dyn LogSink>) -> Self {
        self.log_sink = sink;
        self
    }

    /// Report phase transitions to `sink` as they are recognised.
    #[must_use]
    pub fn with_progress_sink(mut self, sink: Arc<dyn ProgressSink>) -> Self {
        self.progress_sink = sink;
        self
    }

    /// Bound the raw log kept in the returned [`BuildOutcome`] to `capacity` lines in total.
    #[must_use]
    pub const fn with_log_capacity(mut self, capacity: usize) -> Self {
        self.log_capacity = capacity;
        self
    }

    /// Set on the spawned process in addition to `req`'s own [`CommandLine::environment`], after it
    /// (so an entry here can override a same-named variable `CommandLine` itself sets, though none
    /// currently collide). For `groblens::inject::manifest_environment`: `BuildRequest` carries no
    /// general environment map by design (`groblens::inject`'s own module documentation explains
    /// why), so this is the one place a caller that has already called
    /// `groblens::inject::instrumented_request` puts the `LILYFORGE_MANIFEST_PATH` value it also
    /// needs to set on the same process.
    #[must_use]
    pub fn with_extra_env(mut self, extra_env: Vec<(String, String)>) -> Self {
        self.extra_env = extra_env;
        self
    }

    /// Compile one score, once.
    ///
    /// **One build per call.** Concurrency across builds — the queue, the limit, the coalescing —
    /// is [`crate::scheduler`]'s; this method knows nothing about any build but its own.
    ///
    /// Cancellation (contract AC-3) is checked before the spawn, throughout streaming, and again
    /// before the parse; a build cancelled after the child exited but before parsing still returns
    /// [`BuildError::Cancelled`] rather than a misleadingly complete outcome, per the discipline in
    /// `lilycore::cancel`'s own documentation that a cancelled operation publishes nothing.
    ///
    /// **CPU-bound parsing does not run on the executor** (contract AC-5): `parse_output` runs
    /// after the child has fully exited and both readers have finished, on the same task that
    /// awaited them, which is acceptable here because it is bounded by the log capacity rather
    /// than by anything unbounded; a caller on a latency-sensitive executor may still prefer to
    /// call [`Builder::run`] itself from a `spawn_blocking` task, which is what
    /// `apps/lilyforge-cli` does.
    ///
    /// # Errors
    ///
    /// [`BuildError`] when LilyForge itself could not run the build at all: the toolchain is
    /// unusable, the command line failed validation, the output directory cannot be created, the
    /// child cannot be spawned, or the token was already cancelled. **A LilyPond invocation that
    /// ran and produced diagnostics is not an error** (EH-4): it is a [`BuildOutcome`] with
    /// `status: Failed`.
    pub async fn run(&self, req: &BuildRequest, token: &CancellationToken) -> Result<BuildOutcome> {
        token.check()?;

        // A `.ly` file is a program: this is the one place every build passes through.
        if req.approval.is_none() {
            return Err(BuildError::Untrusted);
        }

        if !req.toolchain.binary().as_std_path().is_file() {
            return Err(BuildError::ToolchainUnusable {
                path: req.toolchain.binary().clone(),
                reason: "the binary no longer exists at its recorded path".to_owned(),
            });
        }

        let capabilities = req.toolchain.capabilities().clone();
        let cmdline = CommandLine::build(req, &capabilities).map_err(BuildError::Validation)?;

        std::fs::create_dir_all(req.output_dir.as_std_path()).map_err(|source| {
            BuildError::OutputDirUnwritable {
                path: req.output_dir.clone(),
                source,
            }
        })?;

        cmdline
            .write_settings_files()
            .map_err(|source| BuildError::OutputDirUnwritable {
                path: req.output_dir.clone(),
                source,
            })?;

        // Resolved once, before the spawn: an absolute input path is
        // echoed back verbatim, so giving LilyPond the resolved form here is what lets the pure
        // `parse_output` match its output with plain lexical equality later. See `crate::parse`'s
        // module documentation. `vfs` is created once and threaded through to `parse` below so
        // that the `FileId`s minted here stay valid; see `resolve_known_paths`'s own note.
        let mut vfs = Vfs::new(
            Arc::new(OsFileSystem),
            CaseSensitivity::default_for_platform(),
        );
        let known = resolve_known_paths(req, &mut vfs);
        let entry_id = known
            .get(req.entry_path().unwrap_or(&req.working_dir))
            .copied()
            .unwrap_or_else(|| known_entry_fallback(&known));

        token.check()?;

        let mut command = Command::new(req.toolchain.binary().as_std_path());
        command
            .args(cmdline.argv())
            .current_dir(cmdline.working_dir().as_std_path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        strip_lilyforge_env(&mut command);
        for (key, value) in cmdline.environment() {
            command.env(key, value);
        }
        for (key, value) in &self.extra_env {
            command.env(key, value);
        }

        // Taken before the spawn, so that nothing the child writes is mistaken for what was there.
        let baseline = OutputBaseline::capture(&req.output_dir, SystemTime::now());

        let mut child = command.group_spawn().map_err(|source| BuildError::Spawn {
            binary: req.toolchain.binary().clone(),
            source,
        })?;

        let started_at = Instant::now();
        self.progress_sink.phase(BuildPhase::Starting, started_at);

        let (outcome_kind, streamed) = self
            .stream(&mut child, req.timeout, token, started_at)
            .await;

        match outcome_kind {
            ProcessOutcome::Cancelled => Err(BuildError::Cancelled),
            ProcessOutcome::TimedOut => {
                let (diagnostics, meta) = parse(req, &mut vfs, &known, entry_id, &streamed.lines);
                let files = file_paths_of(&vfs);
                Ok(BuildOutcome {
                    status: BuildStatus::TimedOut,
                    exit_code: None,
                    diagnostics,
                    files,
                    artifacts: Vec::new(),
                    meta,
                    phases: streamed.phases,
                    invocation: invocation_of(req, &cmdline),
                    log: streamed.raw_log,
                })
            }
            ProcessOutcome::Exited(exit_code) => {
                token.check()?;
                let (mut diagnostics, meta) =
                    parse(req, &mut vfs, &known, entry_id, &streamed.lines);
                let files = file_paths_of(&vfs);
                let status = BuildStatus::derive(exit_code, &mut diagnostics, entry_id);
                let artifacts = confirmed_artifacts(req, exit_code, &baseline);
                Ok(BuildOutcome {
                    status,
                    exit_code,
                    diagnostics,
                    files,
                    artifacts,
                    meta,
                    phases: streamed.phases,
                    invocation: invocation_of(req, &cmdline),
                    log: streamed.raw_log,
                })
            }
        }
    }

    /// Spawn the readers, then loop until the child exits, the deadline passes, or the token
    /// fires — whichever comes first.
    async fn stream(
        &self,
        child: &mut command_group::AsyncGroupChild,
        timeout: Option<Duration>,
        token: &CancellationToken,
        started_at: Instant,
    ) -> (ProcessOutcome, Streamed) {
        let stdout = child.inner().stdout.take();
        let stderr = child.inner().stderr.take();

        let (sender, mut receiver) = mpsc::channel::<(Stream, String)>(CHANNEL_CAPACITY);
        let stdout_task = stdout.map(|stream| spawn_reader(stream, Stream::Stdout, sender.clone()));
        let stderr_task = stderr.map(|stream| spawn_reader(stream, Stream::Stderr, sender.clone()));
        drop(sender);

        let deadline = tokio::time::sleep(timeout.unwrap_or(DEFAULT_TIMEOUT));
        tokio::pin!(deadline);

        let mut seq = 0u64;
        let mut streamed = Streamed {
            lines: Vec::new(),
            phases: Vec::new(),
            raw_log: RawLog::new(self.log_capacity),
        };

        let outcome_kind = loop {
            tokio::select! {
                biased;
                () = token.cancelled() => break ProcessOutcome::Cancelled,
                () = &mut deadline => break ProcessOutcome::TimedOut,
                message = receiver.recv() => {
                    if let Some((stream, text)) = message {
                        let line = LogLine { seq, stream, text };
                        seq += 1;
                        if let Some(phase) = BuildPhase::recognise(&line.text) {
                            streamed.phases.push((phase.clone(), started_at.elapsed()));
                            self.progress_sink.phase(phase, Instant::now());
                        }
                        self.log_sink.line(line.clone());
                        streamed.raw_log.push(line.clone());
                        streamed.lines.push(line);
                    } else {
                        let code = child.wait().await.ok().and_then(|status| status.code());
                        break ProcessOutcome::Exited(code);
                    }
                }
            }
        };

        // On a cancellation or a timeout the child is still running and its pipes are still open,
        // so `terminate` must happen *before* the readers are awaited below — otherwise a hung
        // process holding its pipes open would make awaiting them hang too. On a normal exit both
        // readers are already finished, since the pipe's write end closed when the child did, and
        // this is a no-op.
        if matches!(
            outcome_kind,
            ProcessOutcome::Cancelled | ProcessOutcome::TimedOut
        ) {
            terminate(child).await;
        }

        // Whatever had already arrived but was not yet read is still useful evidence — a build
        // that hung after fifty diagnostics should still show them — so it is drained here,
        // after termination, without blocking further.
        while let Ok((stream, text)) = receiver.try_recv() {
            let line = LogLine { seq, stream, text };
            seq += 1;
            streamed.raw_log.push(line.clone());
            streamed.lines.push(line);
        }
        if let Some(task) = stdout_task {
            let _ = task.await;
        }
        if let Some(task) = stderr_task {
            let _ = task.await;
        }

        (outcome_kind, streamed)
    }
}

/// Turn the collected lines into diagnostics, reading each known file's current content fresh so
/// that position conversion is against what LilyPond actually saw.
///
/// Takes the **same** `vfs` that [`resolve_known_paths`] populated, and only that one: a second,
/// freshly created `Vfs` would intern the paths in `known` in whatever order `BTreeMap` iterates
/// them — sorted by path — rather than the order they were first interned in, handing out `FileId`
/// values that do not line up with the ones already recorded in `known`. Reusing the instance is
/// what keeps every `FileId` meaningful throughout one build, per `FileId`'s own documented
/// invariant that it is scoped to the `Vfs` that issued it.
fn parse(
    req: &BuildRequest,
    vfs: &mut Vfs,
    known: &BTreeMap<VfsPath, FileId>,
    entry_id: FileId,
    lines: &[LogLine],
) -> (Vec<Diagnostic>, BuildMeta) {
    for (path, &id) in known {
        if let Ok(bytes) = std::fs::read(path.as_std_path()) {
            if let Ok(text) = lilycore::text::Text::from_bytes(&bytes, path.as_utf8_path()) {
                vfs.set_overlay(id, text);
            }
        }
    }

    let mut ctx = ParseContext {
        vfs,
        entry: entry_id,
        known: known.clone(),
        lilypond_version: req.toolchain.version(),
    };
    parse_output(lines, &mut ctx)
}

/// Confirm artifacts only on exit `0` — the one case worth trusting; a failed or
/// non-zero-but-not-validated compilation may have left a half-written file behind, and reporting
/// that as a produced artifact would be wrong.
///
/// # Exception: an instrumented build
///
/// `groblens`'s probe (ADR-0006) is loaded via `-dinclude-settings` and must be survivable — a
/// probe that fails to load or errors must not fail the *build*, only leave inspection data
/// unavailable. Measured directly: a broken probe include makes `lilypond` itself exit non-zero
/// even though it goes on to write a perfectly normal score — the failure is confined to the
/// Guile error for the included file, not the user's own music. Gating on exit code alone would
/// therefore report a real, freshly written score as if it did not exist, which is worse than the
/// problem this gate was written to prevent (`confirm`'s own freshness check, unchanged, is what
/// actually protects against a half-written file — exit code was never load-bearing for that).
/// The relaxation is scoped tightly: only a request that itself set `include-settings`
/// (`groblens::inject::instrumented_request`'s own marker) skips the exit-code gate; an ordinary
/// build with a genuine syntax error in the user's own score is completely unaffected.
fn confirmed_artifacts(
    req: &BuildRequest,
    exit_code: Option<i32>,
    baseline: &OutputBaseline,
) -> Vec<artifact::Artifact> {
    let instrumented = req.profile.options.contains_key("include-settings");
    if exit_code != Some(0) && !instrumented {
        return Vec::new();
    }
    match lilytool::BinaryFingerprint::of(&OsFileSystem, req.toolchain.binary()) {
        Ok(fingerprint) => artifact::confirm(req, baseline, &fingerprint),
        Err(error) => {
            tracing::warn!(%error, "cannot fingerprint the toolchain binary; artifacts are unrecorded");
            Vec::new()
        }
    }
}

/// Kill the whole process tree: `SIGTERM`, a grace period, then `SIGKILL`, on Unix; a direct kill
/// of the job object on Windows, which has no graceful equivalent.
async fn terminate(child: &mut command_group::AsyncGroupChild) {
    #[cfg(unix)]
    {
        if child.signal(Signal::SIGTERM).is_ok() {
            if tokio::time::timeout(TERMINATE_GRACE, child.wait())
                .await
                .is_err()
            {
                tracing::warn!("the process tree did not exit after SIGTERM; sending SIGKILL");
                let _ = child.kill().await;
            }
        } else {
            let _ = child.kill().await;
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill().await;
    }
}

/// Spawn a detached task reading one stream to end-of-file, sending each line as it arrives.
///
/// Detached rather than scoped for the same reason `lilytool::exec` detaches its readers: a
/// killed child's own children can inherit the pipe, and joining would block for as long as they
/// keep it open. The bounded channel (contract: [`CHANNEL_CAPACITY`]) provides the backpressure
/// that keeps this from growing memory without limit while a slow consumer catches up.
fn spawn_reader<R>(
    stream: R,
    which: Stream,
    sender: mpsc::Sender<(Stream, String)>,
) -> tokio::task::JoinHandle<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
{
    tokio::spawn(async move {
        let mut lines = BufReader::new(stream).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            if sender.send((which, line)).await.is_err() {
                break;
            }
        }
    })
}

/// Strip every environment variable LilyForge itself reads from what the child inherits, per
/// [`crate::cmdline`]'s documentation of why a full `env_clear` is not used instead.
fn strip_lilyforge_env(command: &mut Command) {
    for (key, _) in std::env::vars() {
        if key.starts_with(STRIPPED_ENV_PREFIX) {
            command.env_remove(key);
        }
    }
}

/// Resolve every file in the compilation unit through [`resolve_symlinks`], falling back to the
/// as-given path when resolution fails (the file does not exist, which a fixture's synthetic path
/// legitimately can), interning each into `vfs`.
///
/// `vfs` is threaded through the rest of the build (see [`parse`]) so that every `FileId` handed
/// out here stays valid and stays attached to the same path for the whole call to
/// [`Builder::run`].
fn resolve_known_paths(req: &BuildRequest, vfs: &mut Vfs) -> BTreeMap<VfsPath, FileId> {
    let mut known = BTreeMap::new();
    for file in &req.unit.files {
        let Some(path) = req.paths.get(file) else {
            continue;
        };
        let resolved = resolve_symlinks(path).unwrap_or_else(|_| path.clone());
        let id = vfs.file_id(&resolved);
        known.insert(resolved, id);
    }
    known
}

/// A `FileId` to fall back on when the entry point could not be resolved at all — never reached in
/// practice, since [`CommandLine::build`] already refuses a request whose entry has no resolved
/// path, but a total function is simpler than a fallible one here.
fn known_entry_fallback(known: &BTreeMap<VfsPath, FileId>) -> FileId {
    known
        .values()
        .next()
        .copied()
        .unwrap_or_else(|| FileId::from_raw(0))
}

/// Every path `vfs` has interned, by the `FileId` it issued — the resolution table
/// [`BuildOutcome::files`] carries, since a diagnostic's `FileId` is meaningless once this build's
/// `Vfs` has gone out of scope.
fn file_paths_of(vfs: &Vfs) -> BTreeMap<FileId, VfsPath> {
    vfs.file_ids()
        .filter_map(|id| vfs.path(id).map(|path| (id, path.clone())))
        .collect()
}

fn invocation_of(req: &BuildRequest, cmdline: &CommandLine) -> Invocation {
    Invocation {
        binary: req.toolchain.binary().clone(),
        binary_version: req.toolchain.version(),
        argv: cmdline.argv().to_vec(),
        cwd: cmdline.working_dir().clone(),
        env: cmdline.environment().to_vec(),
        locale: cmdline.locale().to_owned(),
        locale_confirmed: cmdline.locale_confirmed(),
    }
}
